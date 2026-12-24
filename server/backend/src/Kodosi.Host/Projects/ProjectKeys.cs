using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Serialization;
using Kodosi.Data;
using Kodosi.Devices;
using Kodosi.Plans;
using Kodosi.Security;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Projects;

// The keys of a project. The members' devices make and seal them; the server checks who signed each new state,
// that it follows the one before it, and that it is for the people of the project.
public sealed partial class ProjectService
{
    private const int MaximumKeyStateBytes = 3 * 1024 * 1024;
    private const int KeyHistoryPageBytes = 4 * 1024 * 1024;
    private const int KeyHistoryPageStates = 256;
    public const int ProjectPublicKeyLength = 1184 + 32;
    internal const int MaxProjectRecipients = (Limits.MaxDevicesPerUser + 1) * (Limits.MaxProjectMembers + 1);

    internal static (byte[] Key, byte[] Signature) ValidProjectKey(Guid userId, string deviceId, byte[] signingKey, RecipientKeyWrite request)
    {
        var key = Limits.Base64(request.PublicKey, "Project public key", ProjectPublicKeyLength);
        var signature = Limits.Base64(request.Signature, "Project public key signature", IdentityWireFormat.MlDsa65SignatureLength);
        if (key.Length != ProjectPublicKeyLength || !SignatureVerifier.Verify(signingKey, Proofs.ProjectRecipient(userId, deviceId, key), signature))
            throw ApiException.Invalid("Invalid project public key.");
        return (key, signature);
    }

    public async Task RegisterProjectKeyAsync(ApprovedDevice device, RecipientKeyWrite request, CancellationToken ct)
    {
        var userId = device.UserId;
        var (key, signature) = ValidProjectKey(userId, device.Id, device.SigningPublicKey, request);
        var existing = await db.ProjectRecipientKeys.SingleOrDefaultAsync(x => x.DeviceId == device.Id, ct);
        if (existing is not null)
        {
            if (!existing.PublicKey.AsSpan().SequenceEqual(key)) throw ApiException.Conflict("This device already has a different project key.");
            return;
        }
        db.ProjectRecipientKeys.Add(new ProjectRecipientKey { DeviceId = device.Id, UserId = userId, PublicKey = key, Signature = signature });
        await db.SaveChangesAsync(ct);
        await ProjectMembership.NotifyProjectsOfAsync(db, connections, userId, ct);
    }

    public async Task<object> RecipientKeysAsync(Guid caller, Guid userId, CancellationToken ct)
    {
        await devices.RequireRelationAsync(caller, userId, ct);
        var keys = await (from key in db.ProjectRecipientKeys.AsNoTracking()
                          join device in db.Devices on key.DeviceId equals device.Id
                          where key.UserId == userId && !device.Revoked
                          select key).ToListAsync(ct);
        return keys.Select(key => new { key.UserId, key.DeviceId, publicKey = Convert.ToBase64String(key.PublicKey), signature = Convert.ToBase64String(key.Signature) });
    }

    public async Task<object> KeyHistoryAsync(Guid id, Guid userId, long afterVersion, CancellationToken ct)
    {
        var project = await db.Projects.AsNoTracking().SingleOrDefaultAsync(x => x.Id == id, ct) ?? throw ApiException.Missing();
        var members = await MemberIdsAsync(id, ct, invited: true);
        if (!members.Contains(userId)) throw ApiException.Missing();
        if (afterVersion < 0) throw ApiException.Invalid("Invalid project key position.");
        var sizes = await db.ProjectKeyStates.Where(x => x.ProjectId == id && x.Version > afterVersion).OrderBy(x => x.Version)
            .Select(x => new { x.Version, Size = (long)x.Body.Length + x.Signature.Length }).Take(KeyHistoryPageStates).ToListAsync(ct);
        long bytes = 0, last = afterVersion;
        foreach (var state in sizes)
        {
            if (last != afterVersion && bytes + state.Size > KeyHistoryPageBytes) break;
            bytes += state.Size;
            last = state.Version;
        }
        var states = last == afterVersion ? [] : await db.ProjectKeyStates.AsNoTracking()
            .Where(x => x.ProjectId == id && x.Version > afterVersion && x.Version <= last).OrderBy(x => x.Version).ToListAsync(ct);
        return new { ownerUserId = project.OwnerUserId, version = project.KeyVersion, members, states = states.Select(StateDto) };
    }

    private static object StateDto(ProjectKeyState state) => new
    { state.Version, body = Convert.ToBase64String(state.Body), signature = Convert.ToBase64String(state.Signature) };

    public async Task StoreKeysAsync(Guid id, ApprovedDevice device, ProjectKeyWrite request, CancellationToken ct)
    {
        var keys = PrepareKeys(device, request);
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        var project = await RequireMemberForUpdateAsync(id, device.UserId, ct);
        await AppendKeysAsync(project, keys, ct);
        await transaction.CommitAsync(ct);
        connections.Notify(await MemberIdsAsync(id, ct), "projectContent", id);
    }

    private static PreparedKeys? PrepareKeys(ApprovedDevice device, ProjectKeyWrite? request)
    {
        if (request is null) return null;
        if (device.Id != request.DeviceId) throw ApiException.Forbidden("The device that sends the project keys must sign them.");
        var body = Limits.Base64(request.Body, "Project keys", MaximumKeyStateBytes);
        var signature = Limits.Base64(request.Signature, "Project signature", IdentityWireFormat.MlDsa65SignatureLength);
        if (!SignatureVerifier.Verify(device.SigningPublicKey, Proofs.Tagged(DomainTags.ProjectStateV1, body), signature))
            throw ApiException.Forbidden("Invalid project signature.");
        var state = ReadBody<KeyStateBody>(body);
        if (state.AuthorId != device.UserId || state.DeviceId != device.Id)
            throw ApiException.Conflict("Project keys changed; refresh before retrying.");
        if (state.Recipients.Length is 0 or > MaxProjectRecipients || state.Recipients.Any(x => x is null))
            throw ApiException.Invalid("Invalid project recipients.");
        return new PreparedKeys(body, signature, state);
    }

    private async Task AppendKeysAsync(Project project, PreparedKeys? keys, CancellationToken ct)
    {
        if (keys is null)
        {
            if (project.KeyVersion != 0) throw ApiException.Conflict("Refresh the project before changing its members.");
            return;
        }
        var state = keys.State;
        var (version, epoch, userId) = (state.Version, state.Epoch, state.AuthorId);
        if (state.ProjectId != project.Id || state.OwnerUserId != project.OwnerUserId || version != project.KeyVersion + 1)
            throw ApiException.Conflict("Project keys changed; refresh before retrying.");
        var previous = project.KeyVersion == 0 ? null : await db.ProjectKeyStates.AsNoTracking().SingleAsync(x => x.ProjectId == project.Id && x.Version == project.KeyVersion, ct);
        var prior = previous is null ? null : ReadBody<KeyStateBody>(previous.Body);
        HashSet<Guid> oldMembers = prior?.Members.Keys.ToHashSet() ?? [];
        var members = state.Members.Keys.ToHashSet();
        var people = await MemberIdsAsync(project.Id, ct, invited: true);
        var deleted = members.Except(people).ToArray();
        if (!members.IsSupersetOf(people) || !oldMembers.IsSupersetOf(deleted)
            || (deleted.Length != 0 && await db.Users.AnyAsync(x => deleted.Contains(x.Id), ct)))
            throw ApiException.Conflict("Project membership changed; refresh before retrying.");
        if (members.Count > PlanLimits.Safety.ProjectPeople) throw TooManyPeople(PlanLimits.Safety.ProjectPeople);
        if (state.CreatedAtMs < 0 || state.CreatedAtMs > clock.GetUtcNow().ToUnixTimeMilliseconds() + 300_000)
            throw ApiException.Invalid("Invalid project creation time.");
        if (previous is null)
        {
            if (userId != project.OwnerUserId || epoch != 1 || state.PreviousHash != "" || state.PreviousKey is not null)
                throw ApiException.Invalid("The project owner must create its first keys.");
        }
        else
        {
            if (state.PreviousHash != Convert.ToHexStringLower(SHA256.HashData(previous.Body))
                || epoch < previous.Epoch || epoch > previous.Epoch + 1) throw ApiException.Conflict("Project key history changed.");
            var added = members.Except(oldMembers).ToArray();
            var removed = oldMembers.Except(members).ToArray();
            if (userId != project.OwnerUserId && (added.Length != 0 || removed.Any(x => x != userId))) throw ApiException.Forbidden();
            if (removed.Length != 0 && epoch != previous.Epoch + 1) throw ApiException.Invalid("Leaving members requires new project keys.");
        }
        if (state.NoRecovery != project.Speech || project.Speech && state.Recipients.Any(x => DeviceService.IsRecoveryId(x.DeviceId)))
            throw ApiException.Invalid("Speech settings cannot include a recovery key.");
        await RequireIdentitiesAsync(state, prior, ct);
        db.ProjectKeyStates.Add(new ProjectKeyState { ProjectId = project.Id, Version = version, Epoch = epoch, Body = keys.Body, Signature = keys.Signature });
        project.KeyVersion = version;
        await db.SaveChangesAsync(ct);
    }

    private async Task RequireIdentitiesAsync(KeyStateBody state, KeyStateBody? prior, CancellationToken ct)
    {
        // Unchanged identities can belong to absent or deleted members. Only newly supplied
        // identities must match the service's published certificates and signed lists.
        List<DeviceService.IdentityBundle> changed = [];
        Dictionary<Guid, HashSet<string>> listed = [];
        foreach (var (user, identity) in state.Members)
        {
            if (identity is null || identity.UserId != user) throw ApiException.Invalid("Invalid project member.");
            var old = prior?.Members.GetValueOrDefault(user);
            if (old is not null && old.IdentityIncarnationId != identity.IdentityIncarnationId
                && (user == state.OwnerUserId || state.AuthorId != state.OwnerUserId || state.Epoch == prior?.Epoch))
                throw ApiException.Conflict("A project member's identity changed.");
            var updated = old is null || !identity.Matches(old);
            if (updated) changed.Add(identity);
            listed.Add(user, identity.ListedAt(updated || user == state.AuthorId ? state.CreatedAtMs : null));
        }

        // A person who leaves signs against their last identity in the project. That list can have run
        // out since then, and the caller has already proved that the signing device is approved.
        if (prior is not null && !prior.Members.ContainsKey(state.AuthorId)) throw ApiException.Forbidden();
        var signingDevices = listed.GetValueOrDefault(state.AuthorId) ?? prior?.Members[state.AuthorId].ListedAt(null);
        if (signingDevices is null || !signingDevices.Contains(state.DeviceId))
            throw ApiException.Conflict("The project signing device changed.");

        state.ValidateRecipients(listed);
        state.ValidateHistoryKey(prior, listed[state.OwnerUserId]);
        await devices.RequirePublishedAsync(changed, ct);
    }

    private static readonly JsonSerializerOptions SignedJson = new(StrictJson.Options)
    {
        PropertyNameCaseInsensitive = false,
        NumberHandling = JsonNumberHandling.Strict
    };

    private static T ReadBody<T>(byte[] body) where T : class => JsonSerializer.Deserialize<T>(body, SignedJson) ?? throw ApiException.Invalid("Invalid project data.");
    private sealed record PreparedKeys(byte[] Body, byte[] Signature, KeyStateBody State);
    private sealed record SealedBody(string Nonce, string Ciphertext)
    {
        public void Validate()
        {
            if (Limits.Base64Length(Nonce, "Project nonce", 12) != 12 || Limits.Base64Length(Ciphertext, "Project key", 48) != 48)
                throw ApiException.Invalid("Invalid sealed project key.");
        }
    }
    private sealed record RecipientBody(Guid UserId, string DeviceId, string KemCiphertext, SealedBody Sealed);
    // Clients sign these JSON bodies and hash prior key states, so renaming "roomId" breaks both.
    private sealed record KeyStateBody([property: JsonPropertyName("roomId")] Guid ProjectId, Guid OwnerUserId, Guid AuthorId, string DeviceId,
        long Version, long Epoch, long CreatedAtMs, string PreviousHash, Dictionary<Guid, DeviceService.IdentityBundle> Members,
        RecipientBody[] Recipients, SealedBody? PreviousKey, bool NoRecovery = false)
    {
        private const int EnvelopeBytes = 1088 + 32;

        public void ValidateRecipients(Dictionary<Guid, HashSet<string>> listed)
        {
            HashSet<(Guid, string)> seen = [];
            foreach (var recipient in Recipients)
            {
                if (!listed.TryGetValue(recipient.UserId, out var ids) || !ids.Contains(recipient.DeviceId)
                    || !seen.Add((recipient.UserId, recipient.DeviceId))
                    || Limits.Base64Length(recipient.KemCiphertext, "Project key envelope", EnvelopeBytes) != EnvelopeBytes)
                    throw ApiException.Invalid("Invalid project recipients.");
                recipient.Sealed.Validate();
            }
        }

        public void ValidateHistoryKey(KeyStateBody? prior, HashSet<string> ownerDevices)
        {
            if (prior is null) return;
            if (Epoch == prior.Epoch)
            {
                if (PreviousKey != prior.PreviousKey) throw ApiException.Invalid("The project history key changed within an epoch.");
                return;
            }
            if (PreviousKey is not null) PreviousKey.Validate();
            // The sole owner may start fresh after losing every previously addressed device.
            else if (prior.Members.Count != 1 || Members.Count != 1 || prior.Recipients.Any(x => ownerDevices.Contains(x.DeviceId)))
                throw ApiException.Invalid("The project history key is missing.");
        }
    }

    public sealed record RecipientKeyWrite(string PublicKey, string Signature);
    public sealed record ProjectKeyWrite(string DeviceId, string Body, string Signature);
    public sealed record MembershipWrite(ProjectKeyWrite? Keys = null);
}
