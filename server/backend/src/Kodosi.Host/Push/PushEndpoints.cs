using Kodosi.Accounts;

namespace Kodosi.Push;

internal static class PushEndpoints
{
    public static void MapPush(this IEndpointRouteBuilder app)
    {
        var api = app.MapGroup("/api").RequireAuthorization();
        api.MapPut("/me/push-token", (PushTokens.Registration body, DeviceCaller caller, PushTokens tokens, CancellationToken ct) =>
            tokens.RegisterAsync(caller.User.Id, caller.Device.Id, body, ct));
        api.MapDelete("/me/push-token", (DeviceCaller caller, PushTokens tokens, CancellationToken ct) =>
            tokens.RemoveAsync(caller.Device.Id, ct));
    }
}
