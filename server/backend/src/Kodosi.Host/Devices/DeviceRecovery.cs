using Kodosi.Data;
using Kodosi.Projects;
using Kodosi.Security;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Devices;

public sealed partial class DeviceService
{
    private const int RecoveryBoxLength = 4096;

    private Task<Device?> RecoveryDeviceAsync(Guid userId, CancellationToken ct) =>
        db.Devices.SingleOrDefaultAsync(x => x.UserId == userId && !x.Revoked && x.RecoveryBox != null, ct);

    public async Task AddRecoveryKeyAsync(Guid userId, ApprovedDevice device, RecoveryKeyWrite request, CancellationToken ct)
    {
        var (signedCert, signedList) = SignedParts(request);
        var box = Limits.Base64(request.ProjectKeyBox, "Recovery project key", RecoveryBoxLength);
        if (box.Length == 0) throw ApiException.Invalid("The recovery project key is missing.");
        var cert = DeviceCertificate.Parse(signedCert.Bytes);
        if (!IsRecoveryId(cert.DeviceId)) throw ApiException.Invalid("This is not the device identifier of a recovery key.");
        var (projectKey, projectKeySignature) = ProjectService.ValidProjectKey(userId, cert.DeviceId, cert.SigPublicKey, request.ProjectKey);
        if (await RecoveryDeviceAsync(userId, ct) is not null) throw ApiException.Conflict("Remove the current recovery key first.");
        var added = await StageDeviceAsync(userId, device, cert.DeviceId, cert.SigPublicKey, signedCert, signedList, ct);
        added.RecoveryBox = box;
        db.ProjectRecipientKeys.Add(new ProjectRecipientKey { DeviceId = added.Id, UserId = userId, PublicKey = projectKey, Signature = projectKeySignature });
        await db.SaveChangesAsync(ct);
        connections.Notify([userId], "devices");
        await ProjectMembership.NotifyProjectsOfAsync(db, connections, userId, ct);
    }

    public async Task<object> RecoveryBoxAsync(Guid userId, CancellationToken ct)
    {
        var device = await RecoveryDeviceAsync(userId, ct) ?? throw ApiException.Missing();
        return new { deviceId = device.Id, projectKeyBox = Convert.ToBase64String(device.RecoveryBox!) };
    }

    public async Task RecoverAsync(Guid userId, RegisterDevice request, CancellationToken ct)
    {
        var (signedCert, signedList) = SignedParts(request);
        if (await NewDeviceKeyAsync(userId, request, signedCert, ct) is not { } signingKey) return;
        var recovery = await RecoveryDeviceAsync(userId, ct) ?? throw ApiException.Forbidden("This account has no recovery key.");
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        await RequireDeviceSpaceAsync(userId, recovering: true, ct);
        await StageDeviceAsync(userId, ApprovedDevice.From(recovery), request.DeviceId, signingKey, signedCert, signedList, ct);
        await db.SaveChangesAsync(ct); await transaction.CommitAsync(ct);
        connections.Notify([userId], "devices");
    }

    public sealed record RecoveryKeyWrite(string DeviceCertificate, string DeviceCertificateSignature,
        string SignedDeviceList, string SignedDeviceListSignature, string ProjectKeyBox, ProjectService.RecipientKeyWrite ProjectKey) : IAddsDevice;
}
