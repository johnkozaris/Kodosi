using Kodosi.Accounts;
using Kodosi.Data;
using Kodosi.Devices;
using Kodosi.Friends;
using Kodosi.Plans;
using Kodosi.Sessions;
using Kodosi.TerminalConnections;
using Microsoft.AspNetCore.Mvc;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Projects;

public sealed partial class ProjectService(KodosiDbContext db, ConnectionDirectory connections, TimeProvider clock, DeviceService devices, PlanCatalog plans)
{
    private IQueryable<Project> VisibleProjects => db.Projects.Where(x => !x.Dosi && !x.Notes && !x.Speech);

    private async Task<Project> RequireMemberAsync(Guid id, Guid userId, CancellationToken ct)
    {
        var joined = ProjectMembership.ProjectsOf(db, userId);
        return await db.Projects.SingleOrDefaultAsync(x => x.Id == id && joined.Contains(x.Id), ct) ?? throw ApiException.Missing();
    }

    internal async Task<Project> RequireMemberForUpdateAsync(Guid id, Guid userId, CancellationToken ct)
    {
        var project = await LockAsync(id, ct);
        return await ProjectMembership.PeopleOf(db, id).ContainsAsync(userId, ct) ? project : throw ApiException.Missing();
    }

    private async Task<Project> LockAsync(Guid id, CancellationToken ct)
    {
        if (db.Database.CurrentTransaction is null) throw new InvalidOperationException("A project change requires a transaction.");
        return await db.Projects.FromSql($"SELECT * FROM projects WHERE \"Id\" = {id} FOR UPDATE").SingleOrDefaultAsync(ct)
            ?? throw ApiException.Missing();
    }

    internal Task<List<Guid>> MemberIdsAsync(Guid id, CancellationToken ct, bool invited = false) =>
        ProjectMembership.PeopleOf(db, id, invited).Distinct().ToListAsync(ct);

    private IQueryable<Session> SessionsOf(Guid id) => db.Sessions.Where(x => x.ProjectId == id && !x.Ended);

    private async Task<HashSet<Guid>> SessionPeopleAsync(Guid id, CancellationToken ct)
    {
        var sessions = SessionsOf(id).Select(x => x.Id);
        return await SessionAccess.People(db).Where(x => sessions.Contains(x.SessionId)).Select(x => x.UserId).Distinct().ToHashSetAsync(ct);
    }

    public async Task<object> ListAsync(Guid userId, CancellationToken ct)
    {
        var joined = ProjectMembership.ProjectsOf(db, userId);
        var listed = await VisibleProjects.Where(x => joined.Contains(x.Id))
            .OrderBy(x => x.Name).ThenBy(x => x.Id)
            .Select(x => new { x.Id, x.Name, x.OwnerUserId, MarkedUnread = db.UnreadConversations.Any(u => u.ProjectId == x.Id && u.UserId == userId) })
            .ToListAsync(ct);
        var members = await MembersAsync([.. listed.Select(x => x.Id)], userId, ct);
        var hidden = await db.Projects.AsNoTracking().Where(x => x.OwnerUserId == userId && (x.Dosi || x.Notes || x.Speech))
            .Select(x => new { x.Id, x.Dosi, x.Notes, x.Speech }).ToListAsync(ct);
        var invitations = await (from i in db.ProjectInvitations.AsNoTracking()
                                 join project in db.Projects on i.ProjectId equals project.Id
                                 join u in db.Users on i.InviterUserId equals u.Id
                                 where i.UserId == userId
                                 orderby i.CreatedAt descending
                                 select new { i.Id, i.ProjectId, projectName = project.Name, inviterUserId = i.InviterUserId, inviterName = u.DisplayName, i.CreatedAt }).ToListAsync(ct);
        return new
        {
            projects = listed.Select(x => new { x.Id, x.Name, x.OwnerUserId, x.MarkedUnread, members = members[x.Id] }),
            invitations,
            dosi = hidden.SingleOrDefault(x => x.Dosi)?.Id,
            notes = hidden.SingleOrDefault(x => x.Notes)?.Id,
            speech = hidden.SingleOrDefault(x => x.Speech)?.Id
        };
    }

    public async Task<object> OpenAsync(Guid id, Guid userId, CancellationToken ct)
    {
        await RequireMemberAsync(id, userId, ct);
        return new { members = (await MembersAsync([id], userId, ct))[id] };
    }

    /// <summary>The people of these projects, each with the sessions that this person does not get because they are no friends.</summary>
    private async Task<ILookup<Guid, object>> MembersAsync(List<Guid> projects, Guid userId, CancellationToken ct)
    {
        var friends = FriendService.FriendsOf(db, userId);
        var friendOnly = await db.Sessions
            .Where(x => x.ProjectId != null && projects.Contains(x.ProjectId.Value) && !x.Ended
                && x.CloseSignature == null && x.OwnerUserId != userId && !friends.Contains(x.OwnerUserId))
            .GroupBy(x => new { ProjectId = x.ProjectId!.Value, x.OwnerUserId }).Select(group => new { group.Key, Count = group.Count() })
            .ToDictionaryAsync(x => (x.Key.ProjectId, x.Key.OwnerUserId), x => x.Count, ct);
        var people = ProjectMembership.People(db).Where(x => projects.Contains(x.ProjectId)).Select(x => new { x.ProjectId, x.UserId }).Distinct();
        var members = await (from person in people
                             join user in db.Users on person.UserId equals user.Id
                             join project in db.Projects on person.ProjectId equals project.Id
                             orderby user.Handle
                             select new { person.ProjectId, userId = user.Id, user.Handle, user.DisplayName, isOwner = user.Id == project.OwnerUserId }).ToListAsync(ct);
        return members.ToLookup(x => x.ProjectId, object (x) => new
        {
            x.userId, x.Handle, x.DisplayName, x.isOwner, friendOnlyTerminals = friendOnly.GetValueOrDefault((x.ProjectId, x.userId))
        });
    }

    internal async Task NotifyFriendOnlyAsync(Guid? id, IEnumerable<Guid> people)
    {
        if (id is { } project) connections.Notify((await MemberIdsAsync(project, CancellationToken.None)).Except(people), "projects", project);
    }

    public async Task CreateAsync(Guid userId, CreateProject body, CancellationToken ct)
    {
        Limits.Id(body.Id, "Project ID");
        var name = Limits.Text(body.Name, "Project name", 128);
        if (body.Dosi && body.Notes) throw ApiException.Invalid("A project is Dosi's conversation or your notes, not both.");
        if (body.Speech && (body.Dosi || body.Notes)) throw ApiException.Invalid("Speech settings must be separate.");
        var existing = await db.Projects.SingleOrDefaultAsync(x => x.Id == body.Id, ct);
        if (existing is not null)
        {
            if (existing.OwnerUserId != userId || existing.Name != name || existing.Dosi != body.Dosi || existing.Notes != body.Notes || existing.Speech != body.Speech)
                throw ApiException.Conflict("This project ID is already in use.");
            return;
        }
        if (body.Dosi)
        {
            if (await db.Projects.AnyAsync(x => x.OwnerUserId == userId && x.Dosi, ct))
                throw ApiException.Conflict("Dosi already has a conversation.");
        }
        else if (body.Notes)
        {
            if (await db.Projects.AnyAsync(x => x.OwnerUserId == userId && x.Notes, ct))
                throw ApiException.Conflict("Your notes already exist.");
        }
        else if (body.Speech)
        {
            if (await db.Projects.AnyAsync(x => x.OwnerUserId == userId && x.Speech, ct))
                throw ApiException.Conflict("Your speech settings already exist.");
        }
        else
        {
            var owned = await VisibleProjects.CountAsync(x => x.OwnerUserId == userId, ct);
            var mostProjects = (await plans.LimitsAsync(db, userId, ct)).OwnedProjects;
            if (owned >= mostProjects)
                throw ApiException.OverLimit("projects", mostProjects, $"You own {Limits.Count(owned, "project", "projects")}, the most that you can own. Delete a project to make a new one.");
            await RequireProjectCapacityAsync(userId, ct);
        }
        db.Projects.Add(new Project { Id = body.Id, Name = name, OwnerUserId = userId, Dosi = body.Dosi, Notes = body.Notes, Speech = body.Speech });
        await db.SaveChangesAsync(ct); connections.Notify([userId], "projects", body.Id);
    }

    internal static void RefuseHidden(Project project)
    {
        if (project.Dosi) throw ApiException.Forbidden("Dosi's conversation belongs to you alone.");
        if (project.Notes) throw ApiException.Forbidden("Your notes belong to you alone.");
        if (project.Speech) throw ApiException.Forbidden("Your speech settings belong to you alone.");
    }

    public async Task RenameAsync(Guid id, Guid userId, string name, CancellationToken ct)
    {
        var project = await RequireMemberAsync(id, userId, ct);
        if (project.OwnerUserId != userId) throw ApiException.Forbidden();
        RefuseHidden(project);
        project.Name = Limits.Text(name, "Project name", 128);
        await db.SaveChangesAsync(ct);
        await NotifyAsync(id);
        connections.Notify(await SessionPeopleAsync(id, CancellationToken.None), "sessions");
    }

    public async Task DeleteAsync(Guid id, Guid userId, CancellationToken ct)
    {
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        if (!await db.Projects.AnyAsync(x => x.Id == id, ct)) return;
        var project = await RequireMemberForUpdateAsync(id, userId, ct);
        if (project.OwnerUserId != userId) throw ApiException.Forbidden();
        RefuseHidden(project);
        var people = await MemberIdsAsync(id, ct, invited: true);
        var viewers = await SessionPeopleAsync(id, ct);
        var sessions = await RemoveProjectsAsync(db, [project], ct);
        await SessionAccess.CommitAsync(db, connections, sessions, ct);
        connections.Notify(people, "projects", id);
        connections.Notify(viewers, "sessions");
    }

    // Lock the projects before collecting sessions so nobody can attach one during deletion.
    internal static async Task<List<Session>> RemoveProjectsAsync(KodosiDbContext db, IReadOnlyCollection<Project> projects, CancellationToken ct)
    {
        if (projects.Count == 0) return [];
        var ids = projects.Select(x => x.Id).ToArray();
        var sessions = await db.Sessions.Where(x => !x.Ended && x.ProjectId != null && ids.Contains(x.ProjectId.Value)).ToListAsync(ct);
        foreach (var session in sessions) SessionService.LeaveProject(session);
        db.Projects.RemoveRange(projects);
        return sessions;
    }

    public async Task InviteAsync(Guid id, ApprovedDevice device, Invite body, CancellationToken ct)
    {
        var userId = device.UserId;
        var keys = PrepareKeys(device, body.Keys);
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        var project = await RequireMemberForUpdateAsync(id, userId, ct);
        if (project.OwnerUserId != userId) throw ApiException.Forbidden();
        RefuseHidden(project);
        if (!await FriendService.AreFriendsAsync(db, userId, body.UserId, ct)) throw ApiException.Forbidden("Invite an accepted friend.");
        if (await db.ProjectMembers.AnyAsync(x => x.ProjectId == id && x.UserId == body.UserId, ct)) return;
        if (await db.ProjectInvitations.AnyAsync(x => x.ProjectId == id && x.UserId == body.UserId, ct)) return;
        if (await db.ProjectInvitations.CountAsync(x => x.UserId == body.UserId, ct) >= Limits.MaxPendingProjectInvitations)
            throw ApiException.Conflict("This person has too many open project invitations.");
        await RequireProjectCapacityAsync(body.UserId, ct);
        var people = await ProjectMembership.PeopleOf(db, id, invited: true).CountAsync(ct);
        var most = (await plans.LimitsAsync(db, project.OwnerUserId, ct)).ProjectPeople;
        if (people >= most) throw TooManyPeople(most);
        db.ProjectInvitations.Add(new ProjectInvitation { Id = Limits.Id(body.Id, "Invitation ID"), ProjectId = id, UserId = body.UserId, InviterUserId = userId, CreatedAt = clock.GetUtcNow() });
        await db.SaveChangesAsync(ct);
        await AppendKeysAsync(project, keys, ct);
        await transaction.CommitAsync(ct);
        connections.Notify([body.UserId], "projects", id);
        await NotifyAsync(id);
    }

    public async Task ResolveInvitationAsync(Guid id, ApprovedDevice device, bool accept, CancellationToken ct, ProjectKeyWrite? keys = null)
    {
        var userId = device.UserId;
        var leaving = accept ? null : PrepareKeys(device, keys);
        var projectId = await db.ProjectInvitations.Where(x => x.Id == id && x.UserId == userId).Select(x => x.ProjectId).SingleOrDefaultAsync(ct);
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        var project = await LockAsync(projectId, ct);
        var invitation = await db.ProjectInvitations.SingleOrDefaultAsync(x => x.Id == id && x.UserId == userId, ct) ?? throw ApiException.Missing();
        if (accept)
        {
            if (!await FriendService.AreFriendsAsync(db, project.OwnerUserId, userId, ct)) throw ApiException.Forbidden("This invitation is no longer available.");
            if (!await db.ProjectMembers.AnyAsync(x => x.ProjectId == project.Id && x.UserId == userId, ct))
            {
                await RequireProjectCapacityAsync(userId, ct);
                db.ProjectMembers.Add(new ProjectMember { ProjectId = project.Id, UserId = userId });
                // A device can miss both a departure and a block made outside this project.
                await db.Database.ExecuteSqlAsync($"""
                    INSERT INTO cleared_conversations ("ProjectId", "UserId", "Position", "BlockRevision", "BlockChangedThrough")
                    VALUES ({project.Id}, {userId}, 0, 1, {project.ContentSequence})
                    ON CONFLICT ("ProjectId", "UserId") DO UPDATE SET
                        "BlockRevision" = cleared_conversations."BlockRevision" + 1,
                        "BlockChangedThrough" = EXCLUDED."BlockChangedThrough"
                    """, ct);
            }
        }
        db.ProjectInvitations.Remove(invitation);
        if (!accept)
        {
            await db.SaveChangesAsync(ct);
            await AppendKeysAsync(project, leaving, ct);
        }
        var members = await MemberIdsAsync(project.Id, ct);
        var sessions = await SessionsOf(project.Id).ToListAsync(ct);
        var viewers = await SessionAccess.CommitAsync(db, connections, sessions, ct);
        connections.Notify(members.Append(userId), "projects", project.Id);
        connections.Notify(viewers.SelectMany(x => x).Append(userId), "sessions");
    }

    public async Task RemoveMemberAsync(Guid id, ApprovedDevice device, Guid userId, CancellationToken ct, ProjectKeyWrite? keys = null)
    {
        var actor = device.UserId;
        var prepared = PrepareKeys(device, keys);
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        var project = await RequireMemberForUpdateAsync(id, actor, ct);
        if (userId == project.OwnerUserId) throw ApiException.Invalid("The owner cannot leave the project. Delete it instead.");
        if (actor != userId && project.OwnerUserId != actor) throw ApiException.Forbidden();
        var viewers = await SessionPeopleAsync(id, ct);
        var sessions = await SessionsOf(id).ToListAsync(ct);
        await db.ProjectMembers.Where(x => x.ProjectId == id && x.UserId == userId).ExecuteDeleteAsync(ct);
        await db.ProjectInvitations.Where(x => x.ProjectId == id && x.UserId == userId).ExecuteDeleteAsync(ct);
        // A device can miss both departure and rejoin. Its history revision must not go backwards.
        await db.ClearedConversations.Where(x => x.ProjectId == id && x.UserId == userId)
            .ExecuteUpdateAsync(set => set.SetProperty(x => x.Position, 0L), ct);
        await db.UnreadConversations.Where(x => x.ProjectId == id && x.UserId == userId).ExecuteDeleteAsync(ct);
        await AppendKeysAsync(project, prepared, ct);
        var members = await MemberIdsAsync(id, ct);
        foreach (var session in sessions.Where(x => x.OwnerUserId == userId)) SessionService.LeaveProject(session);
        await SessionAccess.CommitAsync(db, connections, sessions, ct);
        connections.Notify(members.Append(userId), "projects", id);
        connections.Notify(viewers.Append(userId), "sessions");
    }

    private async Task RequireProjectCapacityAsync(Guid userId, CancellationToken ct)
    {
        var projects = ProjectMembership.ProjectsOf(db, userId);
        if (await VisibleProjects.CountAsync(x => projects.Contains(x.Id), ct) >= Limits.MaxVisibleProjects)
            throw ApiException.Conflict("Leave a project before you join or make another.");
    }

    private async Task NotifyAsync(Guid id) => connections.Notify(await MemberIdsAsync(id, CancellationToken.None), "projects", id);

    private static ApiException TooManyPeople(int most) =>
        ApiException.OverLimit("projectPeople", most, $"This project can have at most {Limits.Count(most, "person", "people")}, with its open invitations.");

    public sealed record CreateProject(Guid Id, string Name, bool Dosi = false, bool Notes = false, bool Speech = false);
    public sealed record RenameProject(string Name);
    public sealed record Invite(Guid Id, Guid UserId, ProjectKeyWrite? Keys = null);
}
