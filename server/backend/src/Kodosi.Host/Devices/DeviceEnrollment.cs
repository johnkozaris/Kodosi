using Kodosi.Data;
using Kodosi.Security;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Devices;

// How an account gets a device: the first one by itself, each later one with the signature of a device that it already has.
public sealed partial class DeviceService
{
    public async Task EnrollAsync(Guid userId, RegisterDevice request, CancellationToken ct)
    {
        var (signedCert, signedList) = SignedParts(request);
        if (await NewDeviceKeyAsync(userId, request, signedCert, ct) is not { } signingKey) return;
        var cert = DeviceCertificate.Parse(signedCert.Bytes);
        var list = SignedDeviceList.Parse(signedList.Bytes);
        ValidateCertificate(userId, request.DeviceId, cert, signingKey);
        ValidateTime(cert.IssuedAtMs, cert.ExpiresAtMs);
        ValidateTime(list.IssuedAtMs, list.ExpiresAtMs);
        if (!cert.IsSelfSigned || list.UserId != userId.ToString("D") || list.Generation != 1
            || list.Entries.Count != 1 || list.Entries[0].DeviceId != cert.DeviceId
            || list.Entries[0].SignerDeviceId != cert.DeviceId || list.SignerDeviceId != cert.DeviceId)
            throw ApiException.Invalid("The first device must provide one self-signed identity.");
        signedCert.RequireSignedBy(signingKey, DomainTags.DeviceCertV3);
        signedList.RequireSignedBy(signingKey, DomainTags.DeviceListV1);
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        var user = await db.LockUserAsync(userId, ct);
        var resetting = await HasIdentityAsync(userId, ct);
        var removed = resetting ? await ReplaceIdentityAsync(userId, request.DeviceId, signingKey, ct) : [];
        // Dosi's old conversation can outlive the device list. Only an explicit reset clears notes and speech.
        await db.Projects.Where(x => x.OwnerUserId == userId && (x.Dosi || resetting && (x.Notes || x.Speech)))
            .ExecuteDeleteAsync(ct);
        db.Devices.Add(ToDevice(userId, cert, signedCert));
        db.DeviceLists.Add(ToList(userId, list, signedList));
        user.IdentityIncarnationId = Guid.CreateVersion7();
        await CommitDeviceChangesAsync(userId, removed, ct);
    }

    private async Task<Device> StageDeviceAsync(Guid userId, ApprovedDevice signer, string deviceId, byte[] signingKey,
        SignedBody signedCert, SignedBody signedList, CancellationToken ct)
    {
        var current = await db.DeviceLists.SingleAsync(x => x.UserId == userId, ct);
        var previous = SignedDeviceList.Parse(current.Body);
        var next = SignedDeviceList.Parse(signedList.Bytes);
        var cert = DeviceCertificate.Parse(signedCert.Bytes);
        ValidateCertificate(userId, deviceId, cert, signingKey);
        ValidateTime(cert.IssuedAtMs, cert.ExpiresAtMs);
        ValidateSuccessor(userId, previous, next);
        if (cert.SignerDeviceId != signer.Id || next.SignerDeviceId != signer.Id || cert.IsSelfSigned)
            throw ApiException.Forbidden("The approving device must sign the new device and list.");
        if (cert.IssuedAtMs < signer.IssuedAtMs || signer.ExpiresAtMs <= cert.IssuedAtMs)
            throw ApiException.Invalid("The device certificate was issued outside its signer's validity.");
        var expected = previous.Entries.ToDictionary(x => x.DeviceId, x => x.SignerDeviceId, StringComparer.Ordinal);
        if (!expected.TryAdd(cert.DeviceId, cert.SignerDeviceId) || next.Entries.Count != expected.Count
            || next.Entries.Any(x => !expected.TryGetValue(x.DeviceId, out var entry) || entry != x.SignerDeviceId))
            throw ApiException.Invalid("Device approval must preserve the current devices and add only the requested device.");
        if (await db.Devices.AnyAsync(x => x.Id == cert.DeviceId, ct)) throw ApiException.Conflict("This device ID cannot be reused.");
        signedCert.RequireSignedBy(signer.SigningPublicKey, DomainTags.DeviceCertV3);
        signedList.RequireSignedBy(signer.SigningPublicKey, DomainTags.DeviceListV1);
        var device = ToDevice(userId, cert, signedCert);
        db.Devices.Add(device);
        UpdateList(current, next, signedList);
        await db.IdentityResets.Where(x => x.UserId == userId && x.DeviceId == cert.DeviceId).ExecuteDeleteAsync(ct);
        return device;
    }

    // What a device says of itself before another one approves it. Its name goes into the signed certificate as it is.
    private static byte[] RequireNewDevice(string id, string label, string signingKey)
    {
        RequireDeviceId(id);
        if (Limits.Text(label, "Device label", 128) != label) throw ApiException.Invalid("The device label has invisible characters or spaces at its ends.");
        return Limits.Exactly(signingKey, "Signing key", IdentityWireFormat.MlDsa65PublicKeyLength);
    }

    private static void RequireDeviceId(string id)
    {
        if (IsRecoveryId(DeviceIdRules.Require(id))) throw ApiException.Invalid("This device identifier is for a recovery key.");
    }

    private async Task<byte[]?> NewDeviceKeyAsync(Guid userId, RegisterDevice request, SignedBody signedCert, CancellationToken ct)
    {
        RequireDeviceId(request.DeviceId);
        var existing = await db.Devices.AsNoTracking().SingleOrDefaultAsync(x => x.Id == request.DeviceId, ct);
        if (existing is not null)
        {
            if (existing.UserId == userId && !existing.Revoked && signedCert.Is(existing.Certificate, existing.CertificateSignature)) return null;
            throw ApiException.Conflict("This device identity is already registered.");
        }
        var challenge = deviceSessions.ConsumeChallenge(userId, request.ChallengeId);
        var signingKey = Limits.Exactly(request.SigningPublicKey, "Signing key", IdentityWireFormat.MlDsa65PublicKeyLength);
        var pop = Limits.Base64(request.PopSignature, "Possession signature", IdentityWireFormat.MlDsa65SignatureLength);
        if (!SignatureVerifier.Verify(signingKey, Proofs.Tagged(DomainTags.DevicePopV1, challenge), pop))
            throw ApiException.Forbidden("The device possession proof is invalid.");
        return signingKey;
    }

    private static (SignedBody Certificate, SignedBody List) SignedParts(IAddsDevice request) =>
        (SignedBody.Certificate(request.DeviceCertificate, request.DeviceCertificateSignature),
         SignedBody.DeviceList(request.SignedDeviceList, request.SignedDeviceListSignature));

    private async Task RequireDeviceSpaceAsync(Guid userId, bool recovering, CancellationToken ct)
    {
        var most = (await plans.LimitsAsync(db, userId, ct)).Devices;
        var count = await db.Devices.CountAsync(x => x.UserId == userId && !x.Revoked && x.RecoveryBox == null, ct);
        if (count < most) return;
        var full = $"This account has {Limits.Count(count, "device", "devices")}, the most that it can have. Remove a device in Settings on one of your devices, then try again.";
        throw recovering
            ? ApiException.OverLimit("devicesRecovering", most, $"{full} If you have no other device, start fresh on this device.")
            : ApiException.OverLimit("devices", most, full);
    }

    private static void ValidateCertificate(Guid userId, string deviceId, DeviceCertificate cert, byte[] signing)
    {
        if (cert.UserId != userId.ToString("D") || cert.DeviceId != deviceId || !cert.SigPublicKey.AsSpan().SequenceEqual(signing))
            throw ApiException.Invalid("Certificate identity and keys do not match the submitted device.");
    }

    private static Device ToDevice(Guid userId, DeviceCertificate cert, SignedBody signed) => new()
    {
        Id = cert.DeviceId,
        UserId = userId,
        SignerDeviceId = cert.SignerDeviceId,
        Certificate = signed.Bytes,
        CertificateSignature = signed.Signature,
        SigningPublicKey = cert.SigPublicKey,
        IssuedAtMs = cert.IssuedAtMs,
        ExpiresAtMs = cert.ExpiresAtMs,
    };

    public sealed record RegisterDevice(string DeviceId, string SigningPublicKey, Guid ChallengeId,
        string PopSignature, string DeviceCertificate, string DeviceCertificateSignature, string SignedDeviceList, string SignedDeviceListSignature) : IAddsDevice;
}
