using Kodosi.Accounts;
using Microsoft.AspNetCore.Mvc;

namespace Kodosi.Projects;

internal static class ProjectEndpoints
{
    public static void MapProjects(this IEndpointRouteBuilder app)
    {
        app.MapPut("/api/me/project-key", (ProjectService.RecipientKeyWrite body, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            projects.RegisterProjectKeyAsync(caller.Device, body, ct)).RequireAuthorization();
        app.MapGet("/api/users/{userId:guid}/project-keys", async (Guid userId, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            Results.Ok(await projects.RecipientKeysAsync(caller.User.Id, userId, ct))).RequireAuthorization();
        var group = app.MapGroup("/api/projects").RequireAuthorization();
        group.MapGet("/{id:guid}/keys", async (Guid id, long? afterVersion, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            Results.Ok(await projects.KeyHistoryAsync(id, caller.User.Id, afterVersion ?? 0, ct)));
        group.MapPut("/{id:guid}/keys", (Guid id, ProjectService.ProjectKeyWrite body, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            projects.StoreKeysAsync(id, caller.Device, body, ct));
        group.MapGet("/{id:guid}/content", async (Guid id, string? kind, long? after, long? before, int? limit, DeviceCaller caller, ProjectService projects,
            CancellationToken ct) => Results.Ok(await projects.ContentAsync(id, caller.User.Id, kind, after ?? 0, before, limit, ct)));
        group.MapPut("/{id:guid}/content/{itemId:guid}", async (Guid id, Guid itemId, ProjectService.ContentWrite body, DeviceCaller caller, ProjectService projects,
            CancellationToken ct) => Results.Ok(await projects.PutContentAsync(id, itemId, caller.Device, body, ct)));
        group.MapPut("/{id:guid}/cleared", (Guid id, ProjectService.ConversationClear body, DeviceCaller caller, ProjectService projects,
            CancellationToken ct) =>
            projects.ClearConversationAsync(id, caller.User.Id, body.Position, ct));
        group.MapPut("/{id:guid}/unread", (Guid id, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            projects.MarkUnreadAsync(id, caller.User.Id, true, ct));
        group.MapDelete("/{id:guid}/unread", (Guid id, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            projects.MarkUnreadAsync(id, caller.User.Id, false, ct));
        group.MapGet("/", async (DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            Results.Ok(await projects.ListAsync(caller.User.Id, ct)));
        group.MapPost("/", (ProjectService.CreateProject body, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            projects.CreateAsync(caller.User.Id, body, ct));
        group.MapGet("/{id:guid}", async (Guid id, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            Results.Ok(await projects.OpenAsync(id, caller.User.Id, ct)));
        group.MapPatch("/{id:guid}", (Guid id, ProjectService.RenameProject body, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            projects.RenameAsync(id, caller.User.Id, body.Name, ct));
        group.MapDelete("/{id:guid}", (Guid id, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            projects.DeleteAsync(id, caller.User.Id, ct));
        group.MapPost("/{id:guid}/invitations", (Guid id, ProjectService.Invite body, DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
            projects.InviteAsync(id, caller.Device, body, ct));
        foreach (var accept in new[] { true, false })
            group.MapPost($"/invitations/{{id:guid}}/{(accept ? "accept" : "reject")}", (Guid id, [FromBody] ProjectService.MembershipWrite? body,
                DeviceCaller caller, ProjectService projects, CancellationToken ct) =>
                projects.ResolveInvitationAsync(id, caller.Device, accept, ct, body?.Keys));
        group.MapDelete("/{id:guid}/members/{userId:guid}", (Guid id, Guid userId, [FromBody] ProjectService.MembershipWrite? body, DeviceCaller caller,
            ProjectService projects, CancellationToken ct) =>
            projects.RemoveMemberAsync(id, caller.Device, userId, ct, body?.Keys));
    }
}
