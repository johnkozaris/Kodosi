using System.Security.Cryptography;
using System.Text;
using Kodosi.Data;
using Kodosi.Security;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Devices;

public sealed partial class DeviceService
{
    private const int DeviceCodeLength = 64;
    private const int LinkNonceLength = 16;
    private const int LinkProofLength = 32;

    public async Task<object> StartLinkAsync(Guid userId, LinkInit request, CancellationToken ct)
    {
        var signing = RequireNewDevice(request.DeviceId, request.DeviceLabel, request.SigningPublicKey);
        var nonce = Limits.Exactly(request.Nonce, "Nonce", LinkNonceLength);
        var proof = Limits.Exactly(request.Proof, "Proof", LinkProofLength);
        var now = clock.GetUtcNow();
        if (!await db.DeviceLists.AnyAsync(x => x.UserId == userId, ct))
            throw ApiException.Conflict("Register the first device directly.");
        await RequireDeviceSpaceAsync(userId, recovering: false, ct);
        if (await db.Devices.AnyAsync(x => x.Id == request.DeviceId, ct))
            throw ApiException.Conflict("This device identity has already been used.");
        var waiting = await db.DeviceLinks.Where(x => x.UserId == userId && x.State == "pending" && x.ExpiresAt > now).ToListAsync(ct);
        var link = waiting.SingleOrDefault(x => x.DeviceId == request.DeviceId);
        if (link is null)
        {
            if (waiting.Count >= 5) throw new ApiException(429, "Too many pending device approvals.");
            link = new DeviceLink { Id = Guid.CreateVersion7(), UserId = userId, DeviceId = request.DeviceId, SigningPublicKey = signing, ExpiresAt = now.AddMinutes(10) };
            db.DeviceLinks.Add(link);
        }
        else if (!link.SigningPublicKey.AsSpan().SequenceEqual(signing))
            throw ApiException.Conflict("Pending device identity has different keys.");
        var secret = RandomNumberGenerator.GetHexString(DeviceCodeLength, lowercase: true);
        link.DeviceCodeHash = HashCode(secret);
        link.Label = request.DeviceLabel;
        link.Nonce = nonce;
        link.Proof = proof;
        await db.SaveChangesAsync(ct);
        connections.Notify([userId], "devices");
        return new { deviceCode = secret, requestId = link.Id };
    }

    public async Task<object> PendingLinksAsync(Guid userId, CancellationToken ct)
    {
        var now = clock.GetUtcNow();
        var links = await db.DeviceLinks.AsNoTracking().Where(x => x.UserId == userId && x.State == "pending" && x.ExpiresAt > now)
            .OrderBy(x => x.Id).ToListAsync(ct);
        return links.Select(x => new
        {
            requestId = x.Id,
            x.DeviceId,
            deviceLabel = x.Label,
            signingPublicKey = Convert.ToBase64String(x.SigningPublicKey),
            nonce = Convert.ToBase64String(x.Nonce),
            proof = Convert.ToBase64String(x.Proof)
        });
    }

    public async Task ApproveLinkAsync(Guid userId, ApprovedDevice approvingDevice, LinkApprove request, CancellationToken ct)
    {
        var link = await db.DeviceLinks.SingleOrDefaultAsync(x => x.UserId == userId && x.Id == request.RequestId, ct)
            ?? throw ApiException.Missing();
        var (signedCert, signedList) = SignedParts(request);
        var approval = Limits.Exactly(request.ApprovalProof, "Approval proof", LinkProofLength);
        if (link.State == "approved")
        {
            var registered = await db.Devices.SingleOrDefaultAsync(x => x.Id == link.DeviceId && !x.Revoked, ct);
            if (registered is not null && signedCert.Is(registered.Certificate, registered.CertificateSignature)) return;
            throw ApiException.Conflict("The approval has already changed.");
        }
        if (link.State != "pending" || link.ExpiresAt <= clock.GetUtcNow()) throw ApiException.Missing();
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        await RequireDeviceSpaceAsync(userId, recovering: false, ct);
        await StageDeviceAsync(userId, approvingDevice, link.DeviceId, link.SigningPublicKey, signedCert, signedList, ct);
        link.State = "approved"; link.ApprovalProof = approval;
        await db.SaveChangesAsync(ct); await transaction.CommitAsync(ct);
        connections.Notify([userId], "devices");
    }

    public async Task<object> PollLinkAsync(Guid userId, string deviceCode, CancellationToken ct)
    {
        var hash = HashCode(deviceCode);
        var link = await db.DeviceLinks.AsNoTracking().SingleOrDefaultAsync(x => x.UserId == userId && x.DeviceCodeHash == hash, ct)
            ?? throw ApiException.Missing();
        if (link.ExpiresAt <= clock.GetUtcNow()) return new { state = "expired" };
        if (link.State != "approved") return new { state = link.State };
        if (!await db.Devices.AnyAsync(x => x.Id == link.DeviceId && !x.Revoked, ct)) return new { state = "cancelled" };
        return new { state = "approved", approvalProof = Convert.ToBase64String(link.ApprovalProof ?? []) };
    }

    public async Task AcknowledgeLinkAsync(Guid userId, LinkAcknowledge request, CancellationToken ct)
    {
        var hash = HashCode(request.DeviceCode);
        await db.DeviceLinks.Where(x => x.UserId == userId && x.DeviceCodeHash == hash && x.DeviceId == request.DeviceId && x.State == "approved").ExecuteDeleteAsync(ct);
    }

    public async Task CancelLinkAsync(Guid userId, Guid requestId, CancellationToken ct)
    {
        var changed = await db.DeviceLinks.Where(x => x.UserId == userId && x.Id == requestId && x.State == "pending")
            .ExecuteUpdateAsync(set => set.SetProperty(x => x.State, "cancelled"), ct);
        if (changed != 1) throw ApiException.Missing();
        connections.Notify([userId], "devices");
    }

    private static string HashCode(string code) => code is { Length: DeviceCodeLength }
        ? Convert.ToHexStringLower(SHA256.HashData(Encoding.UTF8.GetBytes(code)))
        : throw ApiException.Missing();

    public sealed record LinkInit(string DeviceId, string DeviceLabel, string SigningPublicKey, string Nonce, string Proof);
    public sealed record LinkApprove(Guid RequestId, string DeviceCertificate, string DeviceCertificateSignature, string SignedDeviceList, string SignedDeviceListSignature, string ApprovalProof) : IAddsDevice;
    public sealed record LinkPoll(string DeviceCode);
    public sealed record LinkAcknowledge(string DeviceCode, string DeviceId);
}
