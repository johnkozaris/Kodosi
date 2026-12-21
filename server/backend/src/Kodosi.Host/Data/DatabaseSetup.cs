using Microsoft.EntityFrameworkCore;

namespace Kodosi.Data;

internal static class DatabaseSetup
{
    // Both startup and migration accept only an ordered prefix of this build's history.
    private static async Task<bool> HasPendingAsync(KodosiDbContext db, CancellationToken ct)
    {
        var known = db.Database.GetMigrations().ToArray();
        var applied = (await db.Database.GetAppliedMigrationsAsync(ct)).ToArray();
        var withoutHistory = applied.Length == 0 && await db.Database.SqlQuery<bool>(
            $"SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND table_type = 'BASE TABLE') AS \"Value\"")
            .SingleAsync(ct);
        if (withoutHistory || !applied.SequenceEqual(known.Take(applied.Length)))
            throw new InvalidOperationException("This database uses an unsupported Kodosi schema. Select a fresh database; no data was changed.");
        return applied.Length < known.Length;
    }

    public static async Task MigrateAsync(KodosiDbContext db, CancellationToken ct)
    {
        await HasPendingAsync(db, ct);
        await db.Database.MigrateAsync(ct);
    }

    public static async Task RequireCurrentAsync(KodosiDbContext db, CancellationToken ct)
    {
        if (await HasPendingAsync(db, ct))
            throw new InvalidOperationException("The database schema is not current. Run the server with the argument 'migrate' first; no data was changed.");
    }
}
