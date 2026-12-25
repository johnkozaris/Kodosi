using Kodosi.Data;
using Kodosi.Security;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Devices;

// What other people's devices get to see of an account: its signed list and the certificates that prove it.
public sealed partial class DeviceService
{
    public async Task<(IdentityBundle? Bundle, string Tag)> IdentityAsync(Guid callerId, Guid userId, string? known, CancellationToken ct)
    {
        await RequireRelationAsync(callerId, userId, ct);
        var current = await PublishedLists([userId]).SingleOrDefaultAsync(ct) ?? throw ApiException.Missing();
        var list = current.List;
        if (callerId != userId) ValidateTime(list.IssuedAtMs, list.ExpiresAtMs);
        var incarnation = current.Incarnation ?? throw ApiException.Conflict("Identity is not enrolled.");
        var tag = $"\"{incarnation:N}-{list.Generation}\"";
        if (known == tag) return (null, tag);
        return (Bundle(incarnation, list, await CertificatesAsync([userId], ct)), tag);
    }

    private sealed record PublishedList(DeviceList List, Guid? Incarnation);

    private IQueryable<PublishedList> PublishedLists(Guid[] users) =>
        from list in db.DeviceLists.AsNoTracking()
        join user in db.Users on list.UserId equals user.Id
        where users.Contains(list.UserId)
        select new PublishedList(list, user.IdentityIncarnationId);

    // Fetch only active devices and the signers needed to verify them. UNION visits
    // a shared signer just once and stops at the self-signed first device.
    private Task<List<IdentityDevice>> CertificatesAsync(Guid[] users, CancellationToken ct) =>
        db.Database.SqlQuery<IdentityDevice>($"""
            WITH RECURSIVE chain AS (
                SELECT "UserId", "Id", "SignerDeviceId" FROM devices
                WHERE "UserId" = ANY({users}) AND NOT "Revoked"
                UNION
                SELECT d."UserId", d."Id", d."SignerDeviceId"
                FROM devices d JOIN chain c ON d."UserId" = c."UserId" AND d."Id" = c."SignerDeviceId"
            )
            SELECT d."UserId", d."Id", d."Revoked", d."Certificate", d."CertificateSignature"
            FROM devices d JOIN chain c ON d."Id" = c."Id"
            ORDER BY d."Id"
            """).ToListAsync(ct);

    internal async Task RequirePublishedAsync(IReadOnlyCollection<IdentityBundle> changed, CancellationToken ct)
    {
        if (changed.Count == 0) return;
        var ids = changed.Select(x => x.UserId).ToArray();
        var lists = await PublishedLists(ids).ToDictionaryAsync(x => x.List.UserId, ct);
        var certificates = (await CertificatesAsync(ids, ct)).ToLookup(x => x.UserId);
        foreach (var identity in changed)
        {
            if (!lists.TryGetValue(identity.UserId, out var current) || current.Incarnation is not { } incarnation
                || !identity.Matches(Bundle(incarnation, current.List, certificates[identity.UserId])))
                throw ApiException.Conflict("The project devices changed. Refresh before retrying.");
        }
    }

    private static IdentityBundle Bundle(Guid incarnation, DeviceList list, IEnumerable<IdentityDevice> devices)
    {
        var active = devices.Where(x => !x.Revoked).ToArray();
        var ancestors = devices.Where(x => x.Revoked).ToArray();
        if (!DeviceApproval.Listed(list.Body).SetEquals(active.Select(x => x.Id)))
            throw ApiException.Conflict("The list of devices changed. Refresh before retrying.");
        if (ancestors.Length > IdentityWireFormat.MaxEntries) throw ApiException.Conflict("Device certificate chain is too large.");
        return new IdentityBundle(list.UserId, incarnation,
            new SignedList(Convert.ToBase64String(list.Body), Convert.ToBase64String(list.Signature)),
            active.Select(CertificateWire).ToArray(), ancestors.Select(CertificateWire).ToArray());
    }

    private static Certificate CertificateWire(IdentityDevice device) => new(Convert.ToBase64String(device.Certificate), Convert.ToBase64String(device.CertificateSignature));

    private sealed record IdentityDevice(Guid UserId, string Id, bool Revoked, byte[] Certificate, byte[] CertificateSignature);

    public sealed record Certificate(
        [property: System.Text.Json.Serialization.JsonPropertyName("certificate")] string Body,
        string CertificateSignature);
    public sealed record SignedList(string Body, string Signature);
    public sealed record IdentityBundle(Guid UserId, Guid IdentityIncarnationId,
        SignedList DeviceList, IReadOnlyList<Certificate> Devices, IReadOnlyList<Certificate> CertificateChain)
    {
        internal HashSet<string> ListedAt(long? at)
        {
            var list = SignedDeviceList.Parse(Limits.Base64(DeviceList.Body, "Device list", IdentityWireFormat.MaxSignedDeviceListBodyLength));
            if (at is { } time)
            {
                ValidateTime(list.IssuedAtMs, list.ExpiresAtMs, time);
                foreach (var device in Devices)
                {
                    if (device is null) throw ApiException.Invalid("Invalid project device.");
                    var cert = DeviceCertificate.Parse(Limits.Base64(device.Body, "Device certificate", IdentityWireFormat.MaxDeviceCertificateBodyLength));
                    ValidateTime(cert.IssuedAtMs, cert.ExpiresAtMs, time);
                }
            }
            return list.Entries.Select(x => x.DeviceId).ToHashSet(StringComparer.Ordinal);
        }

        internal bool Matches(IdentityBundle other) =>
            UserId == other.UserId && IdentityIncarnationId == other.IdentityIncarnationId && DeviceList == other.DeviceList
            && Same(Devices, other.Devices) && Same(CertificateChain, other.CertificateChain);

        private static bool Same(IReadOnlyList<Certificate> a, IReadOnlyList<Certificate> b) =>
            a.Count == b.Count && (a.SequenceEqual(b) || a.ToHashSet().SetEquals(b));
    }
}
