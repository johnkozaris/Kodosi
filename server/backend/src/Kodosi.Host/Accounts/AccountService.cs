using System.Security.Claims;
using Kodosi.Admission;
using Kodosi.Data;
using Kodosi.Friends;
using Kodosi.Projects;
using Kodosi.Security;
using Kodosi.Sessions;
using Kodosi.TerminalConnections;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Accounts;

public sealed class AccountService(KodosiDbContext db, ConnectionDirectory connections, DeviceSessions deviceSessions, AccountGate gate, TimeProvider clock)
{
    internal static readonly TimeSpan DeletionMemory = TimeSpan.FromDays(30);

    // The person can change their name on the account page. The tokens that their other devices hold say the old one until they end.
    public async Task FollowNameAsync(User user, ClaimsPrincipal token, CancellationToken ct)
    {
        // A token without the person's profile says nothing about their name.
        if (token.FindFirstValue("preferred_username") is null || CurrentUser.IssuedAt(token) is not { } issued) return;
        if (user.NamedAt >= issued) return;
        var name = CurrentUser.NameOf(token, user.Handle);
        // Remember the newest profile even when the name stayed the same. Another device may have updated it since sign-in.
        var previous = await db.Database.SqlQuery<string>($"""
            UPDATE users SET "DisplayName" = {name}, "NamedAt" = {issued}
            WHERE "Id" = {user.Id} AND ("NamedAt" IS NULL OR "NamedAt" < {issued})
            RETURNING old."DisplayName"
            """).ToListAsync(ct);
        if (previous.Count == 0) return;
        user.NamedAt = issued;
        user.DisplayName = name;
        if (previous[0] == name) return;
        var friends = await FriendService.FriendsOf(db, user.Id).ToListAsync();
        connections.Notify(friends, "friends");
        connections.Notify(friends, "sessions");
        await ProjectMembership.NotifyProjectsOfAsync(db, connections, user.Id);
    }

    public async Task DeleteSignedInAsync(User user, DateTimeOffset? authenticatedAt, CancellationToken ct)
    {
        var now = clock.GetUtcNow();
        CurrentUser.RequireRecentSignIn(authenticatedAt, now, "Sign in again to delete your account.");
        await DeleteAsync(user, now, ct);
    }

    public async Task ForgetAsync(string issuer, string subject, DateTimeOffset deletedAt, CancellationToken ct)
    {
        if (deletedAt < clock.GetUtcNow() - DeletionMemory) return;
        var user = await db.Users.SingleOrDefaultAsync(x => x.Issuer == issuer && x.Subject == subject, ct);
        if (user is null)
        {
            if (await RememberAsync(issuer, subject, deletedAt, ct)) await db.SaveChangesAsync(ct);
            return;
        }
        using var held = await gate.EnterAsync(user.Id, ct);
        await DeleteAsync(user, deletedAt, ct);
    }

    private async Task DeleteAsync(User user, DateTimeOffset deletedAt, CancellationToken ct)
    {
        var userId = user.Id;
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        if (!await RememberAsync(user.Issuer, user.Subject, deletedAt, ct)) return;
        var ownedProjects = await db.Projects.FromSql(
            $"""SELECT * FROM projects WHERE "OwnerUserId" = {userId} ORDER BY "Id" FOR UPDATE""").ToListAsync(ct);
        var friendships = await db.Friendships.Where(x => x.FirstUserId == userId || x.SecondUserId == userId).ToListAsync(ct);
        var owned = await db.Sessions.Where(x => x.OwnerUserId == userId).ToListAsync(ct);
        var viewers = (await SessionAccess.PeopleAsync(db, owned.Select(x => x.Id).ToArray(), ct)).SelectMany(x => x).ToHashSet();
        var joinedProjects = ProjectMembership.ProjectsOf(db, userId, invited: true);
        var projectPeople = await ProjectMembership.People(db, invited: true).Where(x => joinedProjects.Contains(x.ProjectId)).Select(x => x.UserId).Distinct().ToListAsync(ct);
        var memberships = await db.SessionMembers.Where(x => x.UserId == userId).ToListAsync(ct);
        var projectMemberships = await db.ProjectMembers.Where(x => x.UserId == userId).ToListAsync(ct);
        var invitations = await db.ProjectInvitations.Where(x => x.UserId == userId || x.InviterUserId == userId).ToListAsync(ct);
        var devices = await db.Devices.Where(x => x.UserId == userId).ToListAsync(ct);
        var shared = await db.Sessions.UsableBy(db, userId).Where(x => x.OwnerUserId != userId && !x.Ended).ToListAsync(ct);
        var detached = await ProjectService.RemoveProjectsAsync(db, ownedProjects, ct);
        var others = shared.Union(detached.Where(x => x.OwnerUserId != userId)).ToArray();
        db.SessionMembers.RemoveRange(memberships);
        db.Sessions.RemoveRange(owned);
        db.ProjectInvitations.RemoveRange(invitations);
        db.ProjectMembers.RemoveRange(projectMemberships);
        db.Friendships.RemoveRange(friendships);
        db.DeviceLists.RemoveRange(await db.DeviceLists.Where(x => x.UserId == userId).ToListAsync(ct));
        db.Devices.RemoveRange(devices);
        db.Users.Remove(user);
        await SessionAccess.CommitAsync(db, connections, others, ct);
        deviceSessions.Remove(userId);
        foreach (var device in devices) connections.RemoveDevice(userId, device.Id);
        foreach (var session in owned) connections.RemoveSession(session.Id, session.OwnerUserId);
        var people = projectPeople.Where(x => x != userId).ToArray();
        connections.Notify(friendships.Select(x => x.FirstUserId == userId ? x.SecondUserId : x.FirstUserId), "friends");
        connections.Notify(people, "projects");
        connections.Notify(viewers.Concat(people).Concat(others.Select(x => x.OwnerUserId)).Where(x => x != userId), "sessions");
    }

    private async Task<bool> RememberAsync(string issuer, string subject, DateTimeOffset deletedAt, CancellationToken ct)
    {
        var known = await db.DeletedAccounts.SingleOrDefaultAsync(x => x.Issuer == issuer && x.Subject == subject, ct);
        if (known is not null && known.DeletedAt >= deletedAt) return false;
        if (known is null) db.DeletedAccounts.Add(new DeletedAccount { Issuer = issuer, Subject = subject, DeletedAt = deletedAt });
        else known.DeletedAt = deletedAt;
        return true;
    }
}
