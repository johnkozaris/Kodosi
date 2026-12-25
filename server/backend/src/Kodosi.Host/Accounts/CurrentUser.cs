using System.Globalization;
using System.Security.Claims;
using System.Text;
using Kodosi.Data;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Accounts;

public sealed class CurrentUser(KodosiDbContext db, TimeProvider clock)
{
    public static readonly TimeSpan ReauthenticationWindow = TimeSpan.FromMinutes(15);
    private User? loaded;

    public async Task<User> GetAsync(HttpContext context, CancellationToken ct)
    {
        var user = await FindOrCreateAsync(context, ct);
        return user.BannedAt is null ? user : throw ApiException.Banned();
    }

    private async Task<User> FindOrCreateAsync(HttpContext context, CancellationToken ct)
    {
        if (loaded is not null) return loaded;
        var issuer = context.User.FindFirstValue("iss");
        var subject = context.User.FindFirstValue("sub");
        if (string.IsNullOrWhiteSpace(issuer) || string.IsNullOrWhiteSpace(subject) || issuer.Length > 512 || subject.Length > 512)
            throw new ApiException(401, "Sign in to continue.");
        // A later sign-in starts a fresh account, but does not make old tokens
        // or already processed deletion events valid for that account.
        async Task<User?> ExistingAsync()
        {
            var deleted = db.DeletedAccounts.Where(x => x.Issuer == issuer && x.Subject == subject)
                .Select(x => (DateTimeOffset?)x.DeletedAt);
            var account = await db.Users.Where(x => x.Issuer == issuer && x.Subject == subject)
                .Select(user => new { User = user, DeletedAt = deleted.FirstOrDefault() }).SingleOrDefaultAsync(ct);
            var deletion = account is null ? await deleted.SingleOrDefaultAsync(ct) : account.DeletedAt;
            if (deletion is { } at && clock.GetUtcNow() - at <= AccountService.DeletionMemory && !(SignedInAt(context.User) > at))
                throw ApiException.Gone();
            return account?.User;
        }
        loaded = await ExistingAsync();
        if (loaded is not null) return loaded;
        var name = context.User.FindFirstValue("preferred_username");
        if (name is null || name.Length is < 3 or > 64 || !name.All(c => char.IsAsciiLetterOrDigit(c) || c is '_' or '-'))
            throw ApiException.Forbidden("The sign-in service gave no user name that Kodosi can use.");
        var handle = name.ToLowerInvariant();
        var created = new User
        {
            Id = Guid.CreateVersion7(),
            Issuer = issuer,
            Subject = subject,
            Handle = handle,
            DisplayName = NameOf(context.User, handle),
            NamedAt = IssuedAt(context.User),
        };
        db.Users.Add(created);
        try
        {
            await db.SaveChangesAsync(ct);
            loaded = created;
            return loaded;
        }
        catch (DbUpdateException error) when (error.InnerException is Npgsql.PostgresException { SqlState: Npgsql.PostgresErrorCodes.UniqueViolation })
        {
            db.Entry(created).State = EntityState.Detached;
            loaded = await ExistingAsync();
            return loaded ?? throw ApiException.Conflict("Another Kodosi account has this user name.");
        }
    }

    // The name that the person has at the sign-in service, or their user name when they have none there.
    internal static string NameOf(ClaimsPrincipal principal, string handle) =>
        Truncate(principal.FindFirstValue("name"), 128) is { Length: > 0 } name ? name : handle;

    public static DateTimeOffset? SignedInAt(ClaimsPrincipal principal) => ClaimTime(principal, "auth_time");
    internal static DateTimeOffset? IssuedAt(ClaimsPrincipal principal) => ClaimTime(principal, "iat");
    internal static DateTimeOffset? ExpiresAt(ClaimsPrincipal principal) => ClaimTime(principal, "exp");

    private static DateTimeOffset? ClaimTime(ClaimsPrincipal principal, string claim) =>
        long.TryParse(principal.FindFirstValue(claim), CultureInfo.InvariantCulture, out var seconds)
            && seconds >= DateTimeOffset.MinValue.ToUnixTimeSeconds() && seconds <= DateTimeOffset.MaxValue.ToUnixTimeSeconds()
            ? DateTimeOffset.FromUnixTimeSeconds(seconds) : null;

    public static void RequireRecentSignIn(DateTimeOffset? signedInAt, DateTimeOffset now, string refusal)
    {
        if (signedInAt is null || signedInAt > now.AddMinutes(5) || now - signedInAt > ReauthenticationWindow)
            throw ApiException.Forbidden(refusal);
    }

    private static string Truncate(string? value, int maximum)
    {
        var result = new StringBuilder();
        var bytes = 0;
        foreach (var rune in Limits.Visible(value).EnumerateRunes())
        {
            if (Rune.IsControl(rune)) continue;
            if (bytes + rune.Utf8SequenceLength > maximum) break;
            result.Append(rune); bytes += rune.Utf8SequenceLength;
        }
        return result.ToString().Trim();
    }
}
