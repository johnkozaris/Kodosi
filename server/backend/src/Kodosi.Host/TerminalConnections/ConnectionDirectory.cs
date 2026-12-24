using System.Buffers.Binary;
using System.Collections.Concurrent;

namespace Kodosi.TerminalConnections;

public sealed class ConnectionDirectory
{
    internal const int MaximumDeviceConnections = 20_000;
    internal const int MaximumHostedSessions = 65_536;
    internal const int MaximumSessionPipes = 64;
    internal const int MaximumDevicePipes = 256;
    internal const int MaximumCalls = 16;
    private readonly TimeProvider clock;
    private readonly Lock sync = new();
    private readonly Dictionary<Guid, Dictionary<string, Entry>> accounts = [];
    private readonly Dictionary<DeviceConnection, Entry> entries = new(ReferenceEqualityComparer.Instance);
    private readonly Dictionary<Guid, Hosted> hosted = [];
    private readonly ConcurrentDictionary<Guid, Pipe> pipes = new();
    private readonly PeoplePresent present;
    private readonly DeviceRelays relays;
    private bool stopped;

    internal event Action<Guid>? HostChanged;
    internal event Action<SessionReport>? Reported;
    internal event Action<Guid>? PersonAway;

    public ConnectionDirectory(TimeProvider clock) : this(clock, RelayBudget.ServerBytes) { }

    internal ConnectionDirectory(TimeProvider clock, long relayBytes)
    {
        this.clock = clock;
        Relays = new RelayBudget(relayBytes);
        present = new PeoplePresent(clock);
        relays = new DeviceRelays(clock);
    }

    internal RelayBudget Relays { get; }

    internal RelayAllocations Allocations => relays.Allocations;

    internal Revocations Revocations { get; } = new();

    public (bool Online, SessionStatus? Status) Live(Guid sessionId)
    {
        lock (sync) return hosted.TryGetValue(sessionId, out var live) && live.Host.Connection.IsOpen ? (true, live.Status) : (false, null);
    }

    internal IReadOnlyList<(Guid SessionId, SessionStatus Status)> WithAttention(Guid userId)
    {
        lock (sync)
            return accounts.TryGetValue(userId, out var devices)
                ? devices.Values.Where(entry => entry.Connection.IsOpen)
                    .SelectMany(entry => entry.Hosted.Select(sessionId => (SessionId: sessionId, hosted[sessionId].Status)))
                    .Where(session => session.Status is { Attention: true })
                    .Select(session => (session.SessionId, session.Status!)).ToList()
                : [];
    }

    internal bool Away(Guid userId)
    {
        lock (sync) return present.IsAway(userId);
    }

    internal (int Devices, int Pipes, int Hosted) Counts()
    {
        lock (sync) return (entries.Count, pipes.Count, hosted.Count);
    }

    internal DeviceConnection[] Online()
    {
        lock (sync) return entries.Keys.Where(x => x.IsOpen).ToArray();
    }

    public void Notify(IEnumerable<Guid> users, string surface, Guid? projectId = null, long? sequence = null) =>
        Send(users, Wire.Encode(new ChangedNotice(surface, projectId, sequence)));

    public void NotifySession(Guid sessionId, Guid incarnationId, Guid ownerId, string hostDeviceId, IReadOnlyCollection<Guid> people)
    {
        var (online, status) = Live(sessionId);
        Send(people.Where(user => user == ownerId), Wire.Encode(new SessionNotice(sessionId, incarnationId, online, status)),
            connection => connection.DeviceId == hostDeviceId);
        Send(people.Where(user => user != ownerId), Wire.Encode(new SessionNotice(sessionId, incarnationId, online, SessionStatus.ToOthers(status))));
    }

    private void Send(IEnumerable<Guid> users, byte[] message, Func<DeviceConnection, bool>? except = null)
    {
        List<DeviceConnection> targets = [];
        lock (sync)
            foreach (var user in users.Distinct())
                if (accounts.TryGetValue(user, out var devices))
                    targets.AddRange(devices.Values.Select(x => x.Connection).Where(x => except?.Invoke(x) != true));
        foreach (var connection in targets) connection.Send(message);
    }

    internal long Register(DeviceConnection connection)
    {
        var afterUnlock = new AfterUnlock();
        long sequence;
        lock (sync)
        {
            if (stopped) throw new ApiException(503, "The Kodosi server is restarting.");
            var devices = accounts.GetValueOrDefault(connection.UserId);
            var previous = devices?.GetValueOrDefault(connection.DeviceId);
            if (previous is null && ((devices?.Count ?? 0) >= Limits.MaxDevicesPerUser || entries.Count >= MaximumDeviceConnections))
                throw new ApiException(503, "Too many device connections.");
            if (previous is not null)
            {
                DetachLocked(previous, afterUnlock, removed: false);
                devices = accounts.GetValueOrDefault(connection.UserId);
            }
            if (devices is null) accounts[connection.UserId] = devices = [with(StringComparer.Ordinal)];
            var entry = new Entry(connection);
            devices[connection.DeviceId] = entry;
            entries[connection] = entry;
            present.Connected(connection.UserId, connection.DeviceId);
            sequence = Revocations.OfDevices(connection.UserId);
        }
        afterUnlock.Apply(this);
        return sequence;
    }

    internal void Ready(DeviceConnection connection)
    {
        lock (sync)
        {
            if (!entries.TryGetValue(connection, out var entry)) return;
            entry.Ready = true;
            TellHostsLocked(connection.UserId, connection.Hosts ? null : connection);
            TellPresenceLocked(connection.UserId);
        }
    }

    internal void Present(DeviceConnection connection, Presence presence)
    {
        var afterUnlock = new AfterUnlock();
        lock (sync)
        {
            if (!entries.ContainsKey(connection)) return;
            var wasAway = present.IsAway(connection.UserId);
            if (!present.Set(connection.UserId, connection.DeviceId, presence)) return;
            PresenceChangedLocked(connection.UserId, wasAway, afterUnlock);
        }
        afterUnlock.Apply(this);
    }

    internal void ExpirePresence()
    {
        var afterUnlock = new AfterUnlock();
        lock (sync)
            foreach (var userId in present.Expire()) PresenceChangedLocked(userId, wasAway: false, afterUnlock);
        afterUnlock.Apply(this);
    }

    internal void Remove(DeviceConnection connection)
    {
        var afterUnlock = new AfterUnlock();
        lock (sync)
            if (entries.TryGetValue(connection, out var entry)) DetachLocked(entry, afterUnlock, removed: false);
        afterUnlock.Apply(this);
        connection.Abort();
    }

    public void RemoveDevice(Guid userId, string deviceId)
    {
        var afterUnlock = new AfterUnlock();
        lock (sync)
        {
            Revocations.CountDevice(userId);
            if (accounts.GetValueOrDefault(userId)?.GetValueOrDefault(deviceId) is { } entry) DetachLocked(entry, afterUnlock, removed: true);
            else if (present.Forget(userId, deviceId)) PresenceChangedLocked(userId, wasAway: false, afterUnlock);
        }
        afterUnlock.Apply(this);
    }

    internal long Host(DeviceConnection connection, Data.Session session)
    {
        var afterUnlock = new AfterUnlock();
        long revocation;
        lock (sync)
        {
            if (!entries.TryGetValue(connection, out var entry) || !connection.IsOpen) throw ApiException.Conflict("The device connection closed.");
            if (hosted.TryGetValue(session.Id, out var live))
            {
                if (live.Host == entry && live.IncarnationId == session.IncarnationId)
                    return Revocations.OfSession(connection.UserId, session.Id);
                EndPipesLocked(live.Pipes, 409, "This session was replaced.", afterUnlock);
                if (live.Status is not null) afterUnlock.Reports.Add(new SessionReport(session.Id, live.Host.Connection.UserId, null));
                live.Host.Hosted.Remove(session.Id);
                live.Host = entry; live.IncarnationId = session.IncarnationId; live.Status = null;
            }
            else
            {
                if (hosted.Count >= MaximumHostedSessions) throw new ApiException(503, "The server has reached its limit of session connections.");
                hosted[session.Id] = new Hosted(session.IncarnationId, entry);
            }
            entry.Hosted.Add(session.Id);
            afterUnlock.Changed.Add(session.Id);
            revocation = Revocations.OfSession(connection.UserId, session.Id);
        }
        afterUnlock.Apply(this);
        return revocation;
    }

    internal void Share(DeviceConnection connection, Guid sessionId, Guid incarnationId, SessionStatus? status)
    {
        lock (sync)
        {
            if (!hosted.TryGetValue(sessionId, out var live) || live.Host.Connection != connection || live.IncarnationId != incarnationId
                || live.Status == status)
                return;
            live.Status = status;
        }
        HostChanged?.Invoke(sessionId);
        Reported?.Invoke(new SessionReport(sessionId, connection.UserId, status));
    }

    internal void Unhost(DeviceConnection connection, Guid sessionId)
    {
        var afterUnlock = new AfterUnlock();
        lock (sync)
            if (hosted.TryGetValue(sessionId, out var live) && live.Host.Connection == connection) RemoveHostedLocked(sessionId, live, afterUnlock, ended: true);
        afterUnlock.Apply(this);
    }

    public void RemoveSession(Guid sessionId, Guid ownerId)
    {
        var afterUnlock = new AfterUnlock();
        lock (sync)
        {
            Revocations.CountSession(sessionId);
            if (hosted.TryGetValue(sessionId, out var live)) RemoveHostedLocked(sessionId, live, afterUnlock, ended: true);
            else afterUnlock.Reports.Add(new SessionReport(sessionId, ownerId, null));
        }
        afterUnlock.Apply(this);
    }

    internal long Open(DeviceConnection viewer, Guid pipeId, Data.Session session)
    {
        lock (sync)
        {
            if (!entries.TryGetValue(viewer, out var watcher)) throw ApiException.Conflict("The device connection closed.");
            if (!hosted.TryGetValue(session.Id, out var live) || !live.Host.Connection.IsOpen) throw ApiException.Conflict("The session's computer is offline.");
            if (live.IncarnationId != session.IncarnationId) throw ApiException.Conflict("This session was replaced.");
            if (live.Pipes.Count >= MaximumSessionPipes) throw new ApiException(503, "Too many connected participants.");
            if (watcher.Views >= MaximumDevicePipes) throw new ApiException(503, "Too many open views.");
            if (!pipes.TryAdd(pipeId, new Pipe(pipeId, session.Id, viewer, live.Host.Connection))) throw ApiException.Conflict("The view identity is in use.");
            live.Pipes.Add(pipeId);
            watcher.Pipes.Add(pipeId);
            watcher.Views++;
            live.Host.Pipes.Add(pipeId);
            relays.Keep(DevicePair.Of(pipes[pipeId]));
            live.Host.Connection.Send(Wire.Encode(new ViewerNotice(pipeId, session.Id, viewer.UserId, viewer.DeviceId)));
            return Revocations.OfSession(viewer.UserId, session.Id);
        }
    }

    internal void Call(DeviceConnection caller, Guid pipeId, string deviceId)
    {
        lock (sync)
        {
            if (!entries.TryGetValue(caller, out var calling)) throw ApiException.Conflict("The device connection closed.");
            if (accounts.GetValueOrDefault(caller.UserId)?.GetValueOrDefault(deviceId) is not { Ready: true } called || called == calling
                || !called.Connection.Hosts || !called.Connection.IsOpen)
                throw ApiException.Conflict("That computer is not online.");
            if (called.Calls >= MaximumCalls) throw new ApiException(503, "That computer is busy. Try again in a moment.");
            if (calling.Views >= MaximumDevicePipes) throw new ApiException(503, "Too many open views.");
            if (!pipes.TryAdd(pipeId, new Pipe(pipeId, Guid.Empty, caller, called.Connection))) throw ApiException.Conflict("The view identity is in use.");
            calling.Pipes.Add(pipeId);
            calling.Views++;
            called.Pipes.Add(pipeId);
            called.Calls++;
            relays.Keep(DevicePair.Of(pipes[pipeId]));
            called.Connection.Send(Wire.Encode(new CallerNotice(pipeId, caller.UserId, caller.DeviceId)));
        }
    }

    internal void Close(DeviceConnection connection, Guid pipeId)
    {
        if (!pipes.TryGetValue(pipeId, out var pipe) || (pipe.Viewer != connection && pipe.Host != connection)) return;
        var afterUnlock = new AfterUnlock();
        lock (sync)
            if (RemovePipeLocked(pipe)) afterUnlock.Pipes.Add((pipe, 0, "", connection));
        afterUnlock.Apply(this);
    }

    internal void RelayBetween(DeviceConnection from, Guid pipeId)
    {
        Pipe? pipe;
        DevicePair pair;
        Allocation allocation;
        lock (sync)
        {
            if (!pipes.TryGetValue(pipeId, out pipe) || (pipe.Viewer != from && pipe.Host != from)) return;
            pair = DevicePair.Of(pipe);
            if (pair.IsOneDevice) return;
            allocation = relays.Open(pair);
        }
        Span<byte> id = stackalloc byte[sizeof(ulong)];
        BinaryPrimitives.WriteUInt64BigEndian(id, allocation.Id);
        var named = Convert.ToBase64String(id[(sizeof(ulong) - RelayAllocations.IdBytes)..]);
        var now = clock.GetUtcNow().ToUnixTimeMilliseconds();
        foreach (var end in (DeviceConnection[])[pipe.Viewer, pipe.Host])
        {
            var slot = pair.SlotOf(end);
            end.Send(Wire.Encode(new RelayedNotice(pipeId, named, slot, Convert.ToBase64String(allocation.Secrets[slot]), now)));
        }
    }

    internal void SweepRelays()
    {
        lock (sync) relays.Sweep();
    }

    internal int Relay(DeviceConnection from, Guid pipeId, ReadOnlySpan<byte> frame)
    {
        if (!pipes.TryGetValue(pipeId, out var pipe)) return 0;
        var to = pipe.Viewer == from ? pipe.Host : pipe.Host == from ? pipe.Viewer : null;
        if (to is null) return 0;
        var result = to.Relay(frame);
        if (result == Relayed.Sent) return frame.Length;
        const byte trial = 3, receipt = 4;
        if (result is Relayed.Slow or Relayed.Busy && !pipe.IsCall && frame[ConnectionEndpoints.PipeIdBytes] is trial or receipt)
            return 0;
        var message = result == Relayed.Busy
            ? "The Kodosi server is busy. Open the session again in a moment."
            : "The connection is too slow.";
        var afterUnlock = new AfterUnlock();
        lock (sync)
            if (RemovePipeLocked(pipe)) afterUnlock.Pipes.Add((pipe, 503, message, null));
        afterUnlock.Apply(this);
        return 0;
    }

    public void Revoke(Guid sessionId, Func<Guid, string, bool> keep)
    {
        var afterUnlock = new AfterUnlock();
        DeviceConnection host;
        lock (sync)
        {
            Revocations.CountSession(sessionId);
            if (!hosted.TryGetValue(sessionId, out var live)) return;
            host = live.Host.Connection;
            foreach (var pipe in live.Pipes.Select(id => pipes[id]).Where(x => !keep(x.Viewer.UserId, x.Viewer.DeviceId)).ToArray())
                if (RemovePipeLocked(pipe)) afterUnlock.Pipes.Add((pipe, 403, "This session is not shared with you.", null));
        }
        afterUnlock.Apply(this);
        host.Send(Wire.Encode(new AccessChangedNotice(sessionId)));
    }

    public void TellHost(Guid sessionId)
    {
        DeviceConnection host;
        lock (sync)
        {
            if (!hosted.TryGetValue(sessionId, out var live)) return;
            host = live.Host.Connection;
        }
        host.Send(Wire.Encode(new AccessChangedNotice(sessionId)));
    }

    public void Renew(Guid userId, string deviceId, DateTimeOffset expires)
    {
        lock (sync) accounts.GetValueOrDefault(userId)?.GetValueOrDefault(deviceId)?.Connection.ExtendUntil(expires);
    }

    public void StopAll()
    {
        DeviceConnection[] all;
        lock (sync)
        {
            Revocations.CountAll();
            stopped = true;
            all = entries.Keys.ToArray();
            accounts.Clear(); entries.Clear(); hosted.Clear(); pipes.Clear(); present.Clear(); relays.Clear();
        }
        foreach (var connection in all) connection.Close();
    }

    private void DetachLocked(Entry entry, AfterUnlock afterUnlock, bool removed)
    {
        var connection = entry.Connection;
        var away = present.IsAway(connection.UserId);
        foreach (var sessionId in entry.Hosted.ToArray()) RemoveHostedLocked(sessionId, hosted[sessionId], afterUnlock, ended: false);
        foreach (var pipe in entry.Pipes.Select(id => pipes[id]).ToArray())
            if (RemovePipeLocked(pipe))
            {
                var lost = pipe.Host == connection;
                afterUnlock.Pipes.Add((pipe, lost ? 409 : 0, !lost ? "" : pipe.IsCall ? "That computer is not online." : "The session's computer is offline.", connection));
            }
        entries.Remove(connection);
        if (removed) present.Forget(connection.UserId, connection.DeviceId);
        else present.Lost(connection.UserId, connection.DeviceId);
        if (accounts.TryGetValue(connection.UserId, out var devices) && devices.GetValueOrDefault(connection.DeviceId) == entry)
        {
            devices.Remove(connection.DeviceId);
            if (devices.Count == 0) accounts.Remove(connection.UserId);
        }
        if (entry.Ready && connection.Hosts) TellHostsLocked(connection.UserId);
        PresenceChangedLocked(connection.UserId, away, afterUnlock);
        afterUnlock.Aborted.Add(connection);
    }

    private void PresenceChangedLocked(Guid userId, bool wasAway, AfterUnlock afterUnlock)
    {
        TellPresenceLocked(userId);
        if (!wasAway && present.IsAway(userId)) afterUnlock.Away.Add(userId);
    }

    private void TellPresenceLocked(Guid userId)
    {
        if (!accounts.TryGetValue(userId, out var devices)) return;
        foreach (var entry in devices.Values.Where(x => x.Ready))
        {
            var notice = present.Others(userId, entry.Connection.DeviceId);
            if (notice == entry.Told) continue;
            entry.Told = notice;
            entry.Connection.Send(Wire.Encode(notice));
        }
    }

    private void TellHostsLocked(Guid userId, DeviceConnection? only = null)
    {
        if (!accounts.TryGetValue(userId, out var devices)) return;
        var ready = devices.Values.Where(x => x.Ready).ToArray();
        var hosts = ready.Where(x => x.Connection.Hosts && x.Connection.IsOpen).Select(x => x.Connection.DeviceId).Order(StringComparer.Ordinal).ToArray();
        var notice = Wire.Encode(new HostsNotice(hosts));
        foreach (var entry in ready.Where(x => only is null || x.Connection == only)) entry.Connection.Send(notice);
    }

    private void RemoveHostedLocked(Guid sessionId, Hosted live, AfterUnlock afterUnlock, bool ended)
    {
        hosted.Remove(sessionId);
        live.Host.Hosted.Remove(sessionId);
        afterUnlock.Changed.Add(sessionId);
        if (ended)
        {
            EndPipesLocked(live.Pipes, 404, "This session is no longer available.", afterUnlock);
            afterUnlock.Reports.Add(new SessionReport(sessionId, live.Host.Connection.UserId, null));
        }
        else EndPipesLocked(live.Pipes, 409, "The session's computer is offline.", afterUnlock);
    }

    private void EndPipesLocked(IEnumerable<Guid> ids, int status, string message, AfterUnlock afterUnlock)
    {
        foreach (var pipe in ids.Select(id => pipes[id]).ToArray())
            if (RemovePipeLocked(pipe)) afterUnlock.Pipes.Add((pipe, status, message, null));
    }

    private bool RemovePipeLocked(Pipe pipe)
    {
        if (!pipes.TryRemove(new KeyValuePair<Guid, Pipe>(pipe.Id, pipe))) return false;
        if (hosted.TryGetValue(pipe.SessionId, out var live)) live.Pipes.Remove(pipe.Id);
        if (entries.TryGetValue(pipe.Viewer, out var viewer))
        {
            viewer.Pipes.Remove(pipe.Id);
            viewer.Views--;
        }
        if (entries.TryGetValue(pipe.Host, out var host))
        {
            host.Pipes.Remove(pipe.Id);
            if (pipe.IsCall) host.Calls--;
        }
        var pair = DevicePair.Of(pipe);
        relays.Rest(pair, hasPipes: () => viewer?.Pipes.Any(id => DevicePair.Of(pipes[id]) == pair) == true);
        return true;
    }

    private sealed class Entry(DeviceConnection connection)
    {
        public DeviceConnection Connection { get; } = connection;
        public HashSet<Guid> Hosted { get; } = [];
        public HashSet<Guid> Pipes { get; } = [];
        public int Views { get; set; }
        public int Calls { get; set; }
        public bool Ready { get; set; }
        public PresenceNotice? Told { get; set; }
    }

    private sealed class Hosted(Guid incarnationId, Entry host)
    {
        public Guid IncarnationId { get; set; } = incarnationId;
        public Entry Host { get; set; } = host;
        public SessionStatus? Status { get; set; }
        public HashSet<Guid> Pipes { get; } = [];
    }

    private sealed class AfterUnlock
    {
        public List<(Pipe Pipe, int Status, string Message, DeviceConnection? Silent)> Pipes { get; } = [];
        public List<DeviceConnection> Aborted { get; } = [];
        public List<Guid> Changed { get; } = [];
        public List<SessionReport> Reports { get; } = [];
        public List<Guid> Away { get; } = [];

        public void Apply(ConnectionDirectory directory)
        {
            foreach (var connection in Aborted) connection.Abort();
            foreach (var (pipe, status, message, silent) in Pipes)
            {
                var closed = Wire.Encode(new ClosedNotice(pipe.Id, status, message));
                if (pipe.Viewer != silent) pipe.Viewer.Send(closed);
                if (pipe.Host != silent && pipe.Host != pipe.Viewer) pipe.Host.Send(closed);
            }
            foreach (var sessionId in Changed) directory.HostChanged?.Invoke(sessionId);
            foreach (var report in Reports) directory.Reported?.Invoke(report);
            foreach (var userId in Away) directory.PersonAway?.Invoke(userId);
        }
    }
}
