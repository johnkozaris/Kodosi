using System.Globalization;
using System.Net.WebSockets;
using Kodosi.Data;
using Kodosi.Sessions;

namespace Kodosi.TerminalConnections;

// Hears what a device says on its connection, one message after the other, until it leaves.
internal sealed partial class DeviceListener(DeviceConnection connection, MessageReader reader, ConnectionDirectory directory, IServiceScopeFactory scopes,
    RelaySettings relay, ServerMetrics metrics, TimeProvider clock, ILogger logger)
{
    private const int DatabaseCost = 2;
    private static readonly TimeSpan Admission = TimeSpan.FromSeconds(5);
    private TokenBucket messages = new(burst: 4096, eachSecond: 128, clock);
    private TokenBucket statuses = new(burst: 600, eachSecond: 10, clock);
    private TokenBucket presences = new(burst: 30, eachSecond: 1, clock);

    public async Task ListenAsync(CancellationToken ct)
    {
        while (!ct.IsCancellationRequested && await reader.ReadAsync(Wire.MessageBytes, ct) is { } type)
        {
            connection.Heard();
            if (type == WebSocketMessageType.Binary)
            {
                Relay();
                continue;
            }
            if (reader.Length > Wire.ControlBytes) throw ApiException.Invalid("Connection message is too large.");
            var message = Wire.Decode(reader.Message);
            if (!messages.TryTake(message is HostMessage or OpenMessage ? DatabaseCost : 1))
            {
                metrics.Refused("messages");
                Flooded(logger, connection.UserId, connection.DeviceId);
                return;
            }
            await HearAsync(message, ct);
        }
    }

    private void Relay()
    {
        if (reader.Length <= Wire.PipeIdBytes) throw ApiException.Invalid("Terminal channel message is too short.");
        var relayed = directory.Relay(connection, new Guid(reader.Message[..Wire.PipeIdBytes], bigEndian: true), reader.Message);
        if (relayed > 0) metrics.Relayed(relayed - Wire.PipeIdBytes);
    }

    private async Task HearAsync(DeviceMessage message, CancellationToken ct)
    {
        switch (message)
        {
            case PingMessage:
                connection.Send(Wire.Pong);
                break;
            case HostMessage host:
                await HostAsync(host, ct);
                break;
            case UnhostMessage unhost:
                directory.Unhost(connection, unhost.SessionId);
                break;
            case StatusMessage status:
                var reported = SessionStatus.Checked(status.Status);
                if (statuses.TryTake(1)) directory.Share(connection, status.SessionId, status.IncarnationId, reported);
                break;
            case PresenceMessage presence:
                var state = presence.Checked();
                if (presences.TryTake(1)) directory.Present(connection, state);
                break;
            case OpenMessage open:
                await OpenAsync(open, ct);
                break;
            case CallMessage call:
                Call(call);
                break;
            case CloseMessage close:
                directory.Close(connection, close.Pipe);
                break;
            case RelayMessage relayed when relay.Address is not null:
                directory.RelayBetween(connection, relayed.Pipe);
                break;
        }
    }

    private async Task HostAsync(HostMessage host, CancellationToken ct)
    {
        async Task<Session> CheckAsync(SessionService sessions, CancellationToken limit)
        {
            var session = await sessions.HostAsync(host.SessionId, connection.UserId, connection.DeviceId, limit);
            SessionService.Incarnation(session, host.IncarnationId);
            return session;
        }

        var refusal = await AdmitAsync(host.SessionId, CheckAsync,
            enter: session => directory.Host(connection, session), leave: () => directory.Unhost(connection, host.SessionId), ct);
        if (refusal is not null) connection.Send(Wire.Encode(new UnhostedNotice(host.SessionId, refusal.Status, refusal.Message)));
        else await AskAsync((sessions, limit) => sessions.ShowAgainAsync(host.SessionId, limit), ct);
    }

    private async Task OpenAsync(OpenMessage open, CancellationToken ct)
    {
        async Task<Session> CheckAsync(SessionService sessions, CancellationToken limit)
        {
            var session = await sessions.AuthorizedNoTrackingAsync(open.SessionId, connection.UserId, limit);
            SessionService.Incarnation(session, open.IncarnationId);
            return session;
        }

        var refusal = open.Pipe == Guid.Empty ? NoPipe() : await AdmitAsync(open.SessionId, CheckAsync,
            enter: session => directory.Open(connection, open.Pipe, session), leave: () => directory.Close(connection, open.Pipe), ct);
        if (refusal is not null) Refuse(open.Pipe, refusal);
    }

    private void Call(CallMessage call)
    {
        try
        {
            if (call.Pipe == Guid.Empty) throw NoPipe();
            directory.Call(connection, call.Pipe, call.DeviceId);
        }
        catch (ApiException refusal)
        {
            Refuse(call.Pipe, refusal);
        }
    }

    private static ApiException NoPipe() => ApiException.Invalid("A view identity is required.");

    private void Refuse(Guid pipe, ApiException refusal)
    {
        metrics.Refused(refusal.Status.ToString(CultureInfo.InvariantCulture));
        connection.Send(Wire.Encode(new ClosedNotice(pipe, refusal.Status, refusal.Message)));
    }

    // A right that is taken away between the check and the entry counts as a revocation. The right is then checked once more.
    private Task<ApiException?> AdmitAsync(Guid sessionId, Func<SessionService, CancellationToken, Task<Session>> check, Func<Session, long> enter, Action leave,
        CancellationToken ct)
    {
        return AskAsync(async (sessions, limit) =>
        {
            var before = directory.Revocations.OfSession(connection.UserId, sessionId);
            if (enter(await check(sessions, limit)) == before) return;
            try { await check(sessions, limit); }
            catch { leave(); throw; }
        }, ct);
    }

    // The refusal, or null. A database that does not answer in time holds up only this message.
    private async Task<ApiException?> AskAsync(Func<SessionService, CancellationToken, Task> ask, CancellationToken ct)
    {
        using var limit = CancellationTokenSource.CreateLinkedTokenSource(ct);
        limit.CancelAfter(Admission);
        try
        {
            await using var scope = scopes.CreateAsyncScope();
            await ask(scope.ServiceProvider.GetRequiredService<SessionService>(), limit.Token);
            return null;
        }
        catch (ApiException refusal)
        {
            return refusal;
        }
        catch (Exception error) when (!ct.IsCancellationRequested && (error is OperationCanceledException || Failures.IsDatabaseUnavailable(error)))
        {
            return new ApiException(503, "The server could not check this session; try again.");
        }
    }

    [LoggerMessage(Level = LogLevel.Warning, Message = "Device connection closed for too many messages: account {Account}, device {Device}")]
    private static partial void Flooded(ILogger logger, Guid account, string device);
}
