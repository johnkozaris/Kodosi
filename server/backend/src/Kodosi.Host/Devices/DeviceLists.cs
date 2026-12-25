using Kodosi.Data;
using Kodosi.Projects;
using Kodosi.Security;
using Kodosi.Sessions;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Devices;

// The signed list of an account's devices, and what ends with a device that leaves it.
public sealed partial class DeviceService
{
    public async Task ReplaceListAsync(ApprovedDevice signer, ReplaceDeviceList request, CancellationToken ct)
    {
        var userId = signer.UserId;
        var current = await db.DeviceLists.SingleOrDefaultAsync(x => x.UserId == userId, ct)
            ?? throw ApiException.Missing();
        var signed = SignedBody.DeviceList(request.SignedDeviceList, request.SignedDeviceListSignature);
        if (signed.Is(current.Body, current.Signature)) return;
        var next = SignedDeviceList.Parse(signed.Bytes);
        var previous = SignedDeviceList.Parse(current.Body);
        if (next.SignerDeviceId != signer.Id) throw ApiException.Forbidden("The device that sends the list must sign it.");
        ValidateSuccessor(userId, previous, next);
        var old = previous.Entries.ToDictionary(x => x.DeviceId);
        if (next.Entries.Count == 0 || next.Entries.Any(x => !old.TryGetValue(x.DeviceId, out var entry) || entry.SignerDeviceId != x.SignerDeviceId))
            throw ApiException.Invalid("Device removal cannot add or change existing device identities.");
        signed.RequireSignedBy(signer.SigningPublicKey, DomainTags.DeviceListV1);
        var retained = next.Entries.Select(x => x.DeviceId).ToHashSet(StringComparer.Ordinal);
        var removed = await db.Devices.Where(x => x.UserId == userId && !x.Revoked && !retained.Contains(x.Id)).ToListAsync(ct);
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        foreach (var device in removed) device.Revoked = true;
        await db.PushTokens.Where(x => x.UserId == userId && !retained.Contains(x.DeviceId)).ExecuteDeleteAsync(ct);
        UpdateList(current, next, signed);
        var affected = removed.Count == 0 ? [] : await InvalidateUserSessionsAsync(userId, removed, ct);
        await db.SaveChangesAsync(ct);
        await transaction.CommitAsync(ct);
        foreach (var device in removed) { deviceSessions.Remove(userId, device.Id); connections.RemoveDevice(userId, device.Id); }
        await PublishSessionChangesAsync(userId, affected, removed, ct);
        connections.Notify([userId], "devices");
        // Each day a device signs the same list again. Then the projects have nothing to look at.
        if (removed.Count > 0) await ProjectMembership.NotifyProjectsOfAsync(db, connections, userId, ct);
    }

    private void ValidateSuccessor(Guid userId, SignedDeviceList previous, SignedDeviceList next)
    {
        ValidateTime(next.IssuedAtMs, next.ExpiresAtMs);
        if (next.UserId != userId.ToString("D") || next.Generation != checked(previous.Generation + 1)
            || next.IssuedAtMs <= previous.IssuedAtMs)
            throw ApiException.Conflict("The signed device list does not extend the current generation.");
    }

    private static DeviceList ToList(Guid userId, SignedDeviceList list, SignedBody signed)
    {
        var stored = new DeviceList { UserId = userId }; UpdateList(stored, list, signed); return stored;
    }

    private static void UpdateList(DeviceList stored, SignedDeviceList list, SignedBody signed)
    {
        stored.Generation = list.Generation;
        stored.Body = signed.Bytes; stored.Signature = signed.Signature; stored.IssuedAtMs = list.IssuedAtMs; stored.ExpiresAtMs = list.ExpiresAtMs;
    }

    private async Task<List<Session>> InvalidateUserSessionsAsync(Guid userId, IReadOnlyCollection<Device> removed, CancellationToken ct)
    {
        var hosts = removed.Select(x => x.Id).ToHashSet(StringComparer.Ordinal);
        var affected = await db.Sessions.UsableBy(db, userId).Where(x => !x.Ended).ToListAsync(ct);
        foreach (var session in affected)
        {
            session.AuthorizationRevision = checked(session.AuthorizationRevision + 1);
            if (hosts.Contains(session.HostDeviceId)) SessionService.End(session, clock.GetUtcNow());
        }
        return affected;
    }

    private async Task PublishSessionChangesAsync(Guid userId, List<Session> affected, IReadOnlyCollection<Device> removed, CancellationToken ct)
    {
        var gone = removed.Select(x => x.Id).ToHashSet(StringComparer.Ordinal);
        await SessionAccess.RevokeAsync(db, connections, affected, ct, (user, device) => user != userId || !gone.Contains(device));
        var ended = affected.Where(x => x.Ended).Select(x => x.Id).ToArray();
        if (ended.Length == 0) return;
        connections.Notify((await SessionAccess.PeopleAsync(db, ended, ct)).SelectMany(x => x).Append(userId), "sessions");
    }

    public sealed record ReplaceDeviceList(string SignedDeviceList, string SignedDeviceListSignature);
}
