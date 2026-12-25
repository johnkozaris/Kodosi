using System.Globalization;
using System.Net.WebSockets;
using System.Text.Json;
using Kodosi.Accounts;
using Kodosi.Data;
using Kodosi.Devices;
using Kodosi.Security;
using Kodosi.Sessions;

namespace Kodosi.TerminalConnections;

internal static partial class ConnectionEndpoints
{
    private static readonly TimeSpan Handshake = TimeSpan.FromSeconds(10);

    public static void MapTerminalConnections(this IEndpointRouteBuilder app) =>
        app.MapGet("/ws/device", RunAsync).RequireAuthorization().RequireRateLimiting(RateLimits.Socket);

    private static async Task RunAsync(HttpContext context, IServiceScopeFactory scopes, ConnectionDirectory directory, DeviceSessions deviceSessions,
        RelaySettings relay, ServerMetrics metrics, TimeProvider clock, ILoggerFactory loggers)
    {
        if (!context.WebSockets.IsWebSocketRequest) { context.Response.StatusCode = StatusCodes.Status400BadRequest; return; }
        var logger = loggers.CreateLogger("TerminalConnections");
        User user;
        await using (var scope = scopes.CreateAsyncScope())
            user = await scope.ServiceProvider.GetRequiredService<CurrentUser>().GetAsync(context, context.RequestAborted);
        if (CurrentUser.ExpiresAt(context.User) is not { } expires || expires <= clock.GetUtcNow())
        {
            context.Response.StatusCode = StatusCodes.Status401Unauthorized;
            return;
        }
        using var socket = await context.WebSockets.AcceptWebSocketAsync();
        using var reader = new MessageReader(socket);
        DeviceConnection? connection = null;
        string? deviceId = null;
        try
        {
            using (var handshake = CancellationTokenSource.CreateLinkedTokenSource(context.RequestAborted))
            {
                handshake.CancelAfter(Handshake);
                (deviceId, var secret, var hosts) = await HelloAsync(socket, reader, handshake.Token);
                await RequireSessionAsync(socket, deviceSessions, user.Id, deviceId, secret, handshake.Token);
                var beforeRevocation = directory.Revocations.OfDevices(user.Id);
                await RequireApprovedAsync(scopes, user.Id, deviceId, handshake.Token);
                connection = new DeviceConnection(socket, user.Id, deviceId, directory.Relays, clock, hosts);
                connection.ExtendUntil(expires);
                if (directory.Register(connection) != beforeRevocation)
                    await RequireApprovedAsync(scopes, user.Id, deviceId, handshake.Token);
            }
            connection.Send(Wire.Encode(new ReadyNotice(relay.Place)));
            directory.Ready(connection);
            using var lifetime = CancellationTokenSource.CreateLinkedTokenSource(context.RequestAborted, connection.Stopped, connection.Expired);
            await new DeviceListener(connection, reader, directory, scopes, relay, metrics, clock, logger).ListenAsync(lifetime.Token);
        }
        catch (Exception error) when (error is ApiException or JsonException or InvalidOperationException or KeyNotFoundException or FormatException
                                      or WebSocketException or OperationCanceledException or IOException or TimeoutException)
        {
            if (connection is not null) Ended(logger, error.GetType().Name);
            else
            {
                var reason = error is ApiException refusal ? refusal.Status.ToString(CultureInfo.InvariantCulture) : error.GetType().Name;
                metrics.Refused(reason);
                Refused(logger, user.Id, deviceId, reason, error is ApiException ? error.Message : "");
            }
        }
        finally
        {
            if (connection is not null)
            {
                directory.Remove(connection);
                await connection.DisposeAsync();
            }
            else socket.Abort();
        }
    }

    private static async Task<(string DeviceId, string? Session, bool Hosts)> HelloAsync(WebSocket socket, MessageReader reader, CancellationToken ct)
    {
        if (await reader.ReadAsync(Wire.ControlBytes, ct) != WebSocketMessageType.Text) throw ApiException.Invalid("Expected device connection hello.");
        using var hello = JsonDocument.Parse(reader.Memory, new JsonDocumentOptions { MaxDepth = 32, AllowDuplicateProperties = false });
        var root = hello.RootElement;
        if (root.GetProperty("type").GetString() != "hello") throw ApiException.Invalid("Expected device connection hello.");
        var version = root.GetProperty("protocolVersion").GetInt32();
        if (version is < ContractVersions.OldestTerminalConnection or > ContractVersions.TerminalConnection)
        {
            await socket.SendAsync(Wire.Encode(new RefusedNotice("version", ContractVersions.OldestTerminalConnection, ContractVersions.TerminalConnection)),
                WebSocketMessageType.Text, true, ct);
            throw ApiException.Invalid("Unsupported terminal connection protocol.");
        }
        var hosts = root.GetProperty("hosts").GetBoolean();
        return (DeviceIdRules.Require(root.GetProperty("deviceId").GetString()), root.GetProperty("deviceSession").GetString(), hosts);
    }

    private static async Task RequireSessionAsync(WebSocket socket, DeviceSessions deviceSessions, Guid userId, string deviceId, string? secret,
        CancellationToken ct)
    {
        if (deviceSessions.Holds(userId, deviceId, secret)) return;
        await socket.SendAsync(Wire.Encode(new RefusedNotice("deviceSession")), WebSocketMessageType.Text, true, ct);
        throw new ApiException(428, "A device session is required.");
    }

    private static async Task RequireApprovedAsync(IServiceScopeFactory scopes, Guid userId, string deviceId, CancellationToken ct)
    {
        await using var scope = scopes.CreateAsyncScope();
        await scope.ServiceProvider.GetRequiredService<DeviceService>().RequireDeviceAsync(userId, deviceId, ct);
    }

    [LoggerMessage(Level = LogLevel.Debug, Message = "Device connection ended: {Failure}")]
    private static partial void Ended(ILogger logger, string failure);

    [LoggerMessage(Level = LogLevel.Information, Message = "Connection refused: account {Account}, device {Device}, reason {Reason}: {Detail}")]
    private static partial void Refused(ILogger logger, Guid account, string? device, string reason, string detail);
}
