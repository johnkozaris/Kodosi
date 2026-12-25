using Kodosi.Data;
using Kodosi.Projects;
using Kodosi.Plans;
using Kodosi.Security;
using Kodosi.Sessions;
using Kodosi.TerminalConnections;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Devices;

public sealed partial class DeviceService(KodosiDbContext db, ConnectionDirectory connections, DeviceSessions deviceSessions, TimeProvider clock,
    PlanCatalog plans)
{
    public async Task<ApprovedDevice> RequireDeviceAsync(Guid userId, string deviceId, CancellationToken ct, bool allowExpiredList = false)
    {
        if (IsRecoveryId(deviceId)) throw ApiException.Forbidden("A recovery key cannot act as a device.");
        var found = await (from device in db.Devices
                           join user in db.Users on device.UserId equals user.Id
                           join list in db.DeviceLists on device.UserId equals list.UserId
                           where device.Id == deviceId && device.UserId == userId && user.BannedAt == null
                           select new { device.SigningPublicKey, device.IssuedAtMs, device.ExpiresAtMs, device.Revoked, ListBody = list.Body, ListExpiresAtMs = list.ExpiresAtMs })
            .SingleOrDefaultAsync(ct);
        if (found is null || !DeviceApproval.IsCurrent(found.Revoked, found.ExpiresAtMs, found.ListExpiresAtMs, clock.GetUtcNow().ToUnixTimeMilliseconds(), allowExpiredList))
            throw ApiException.Forbidden("Approve this device before you use shared sessions.");
        if (!DeviceApproval.Listed(found.ListBody).Contains(deviceId))
            throw ApiException.Forbidden("This device was removed.");
        return new ApprovedDevice(deviceId, userId, found.SigningPublicKey, found.IssuedAtMs, found.ExpiresAtMs);
    }

    public async Task<HashSet<(Guid UserId, string DeviceId)>> ApprovedAsync(IReadOnlyCollection<(Guid UserId, string DeviceId)> candidates, CancellationToken ct)
    {
        var ids = candidates.Select(x => x.DeviceId).Distinct().ToArray();
        var users = candidates.Select(x => x.UserId).Distinct().ToArray();
        var devices = await (from device in db.Devices
                             join user in db.Users on device.UserId equals user.Id
                             where ids.Contains(device.Id) && user.BannedAt == null && device.RecoveryBox == null
                             select new { device.Id, device.UserId, device.Revoked, device.ExpiresAtMs })
            .ToListAsync(ct);
        var lists = await db.DeviceLists.Where(x => users.Contains(x.UserId)).Select(x => new { x.UserId, x.Body, x.ExpiresAtMs }).ToDictionaryAsync(x => x.UserId, ct);
        var now = clock.GetUtcNow().ToUnixTimeMilliseconds();
        var listed = new Dictionary<Guid, HashSet<string>>();
        var approved = new HashSet<(Guid, string)>();
        foreach (var device in devices)
        {
            if (!lists.TryGetValue(device.UserId, out var list)
                || !DeviceApproval.IsCurrent(device.Revoked, device.ExpiresAtMs, list.ExpiresAtMs, now, allowExpiredList: false))
                continue;
            if (!listed.TryGetValue(device.UserId, out var entries)) listed[device.UserId] = entries = DeviceApproval.Listed(list.Body);
            if (entries.Contains(device.Id)) approved.Add((device.UserId, device.Id));
        }
        return approved;
    }

    public async Task<ApprovedDevice> RequireProofAsync(HttpContext context, Guid userId, CancellationToken ct, bool allowExpiredList)
    {
        var deviceId = context.Request.Headers["X-Kodosi-Device-Id"].ToString();
        if (!deviceSessions.Holds(userId, deviceId, context.Request.Headers["X-Kodosi-Device-Session"]))
            throw new ApiException(428, "A device session is required.");
        return await RequireDeviceAsync(userId, deviceId, ct, allowExpiredList);
    }

    public object CreateChallenge(Guid userId)
    {
        var challenge = deviceSessions.NewChallenge(userId);
        return new { challengeId = challenge.Id, challengeBytes = Convert.ToBase64String(challenge.Bytes) };
    }

    public async Task<object> OpenDeviceSessionAsync(Guid userId, OpenDeviceSession request, CancellationToken ct)
    {
        var deviceId = DeviceIdRules.Require(request.DeviceId);
        var challenge = deviceSessions.ConsumeChallenge(userId, request.ChallengeId);
        var device = await RequireDeviceAsync(userId, deviceId, ct, allowExpiredList: true);
        var signature = Limits.Base64(request.Signature, "Device signature", IdentityWireFormat.MlDsa65SignatureLength);
        if (!SignatureVerifier.Verify(device.SigningPublicKey, Proofs.DeviceSession(userId, deviceId, request.ChallengeId, challenge), signature))
            throw ApiException.Forbidden("Invalid device proof.");
        return new { session = deviceSessions.Open(userId, deviceId) };
    }

    internal static bool IsRecoveryId(string deviceId) => Guid.TryParse(deviceId, out var id) && id.Version == 8;

    public async Task RequireRelationAsync(Guid callerId, Guid userId, CancellationToken ct)
    {
        if (callerId == userId) return;
        if (await Friends.FriendService.AreFriendsAsync(db, callerId, userId, ct)) return;
        var people = SessionAccess.People(db);
        if (await db.Sessions.AnyAsync(s => !s.Ended
                && ((s.OwnerUserId == userId && people.Any(p => p.SessionId == s.Id && p.UserId == callerId))
                    || (s.OwnerUserId == callerId && people.Any(p => p.SessionId == s.Id && p.UserId == userId))), ct))
            return;
        if (await ProjectMembership.ProjectsOf(db, callerId, invited: true).Intersect(ProjectMembership.ProjectsOf(db, userId, invited: true)).AnyAsync(ct)) return;
        throw ApiException.Missing();
    }

    private void ValidateTime(long issuedAt, long? expiresAt) =>
        ValidateTime(issuedAt, expiresAt, clock.GetUtcNow().ToUnixTimeMilliseconds());

    private static void ValidateTime(long issuedAt, long? expiresAt, long now)
    {
        if (issuedAt > now + 300_000 || expiresAt <= now)
            throw ApiException.Invalid("The device proof is expired or dated in the future.");
    }

    public sealed record OpenDeviceSession(string DeviceId, Guid ChallengeId, string Signature);
}
