namespace Kodosi.TerminalConnections;

// The devices that each person is at now. The lock of the directory guards it.
internal sealed class PeoplePresent(TimeProvider clock)
{
    internal static readonly TimeSpan Lease = TimeSpan.FromSeconds(150);
    internal static readonly TimeSpan Grace = TimeSpan.FromSeconds(30);
    private readonly Dictionary<Guid, Dictionary<string, Held>> people = [];

    public bool IsAway(Guid userId) => !people.ContainsKey(userId);

    // What the other devices of the person say, for this one.
    public PresenceNotice Others(Guid userId, string deviceId)
    {
        var others = people.GetValueOrDefault(userId)?.Where(x => x.Key != deviceId).Select(x => x.Value.State).ToArray() ?? [];
        return new PresenceNotice(others.Contains(Presence.Kodosi), others.Contains(Presence.Here));
    }

    // False when the device said that before.
    public bool Set(Guid userId, string deviceId, Presence state)
    {
        if (state == Presence.Away) return Forget(userId, deviceId);
        if (!people.TryGetValue(userId, out var devices)) people[userId] = devices = [with(StringComparer.Ordinal)];
        var now = clock.GetUtcNow();
        if (devices.TryGetValue(deviceId, out var held) && held.State == state)
        {
            held.Renewed = now;
            return false;
        }
        devices[deviceId] = new Held(state, now);
        return true;
    }

    public bool Forget(Guid userId, string deviceId)
    {
        if (!people.TryGetValue(userId, out var devices) || !devices.Remove(deviceId)) return false;
        if (devices.Count == 0) people.Remove(userId);
        return true;
    }

    public void Connected(Guid userId, string deviceId) => Of(userId, deviceId)?.Lost = null;

    // The device can come back within the grace.
    public void Lost(Guid userId, string deviceId) => Of(userId, deviceId)?.Lost = clock.GetUtcNow();

    // The people who are at a device less than before.
    public List<Guid> Expire()
    {
        var now = clock.GetUtcNow();
        List<Guid> changed = [];
        foreach (var (userId, devices) in people)
        {
            var before = devices.Count;
            foreach (var (deviceId, held) in devices)
                if (held.EndedAt(now)) Forget(userId, deviceId);
            if (before != devices.Count) changed.Add(userId);
        }
        return changed;
    }

    public void Clear() => people.Clear();

    private Held? Of(Guid userId, string deviceId) => people.GetValueOrDefault(userId)?.GetValueOrDefault(deviceId);

    private sealed class Held(Presence state, DateTimeOffset renewed)
    {
        public Presence State { get; } = state;
        public DateTimeOffset Renewed { get; set; } = renewed;
        public DateTimeOffset? Lost { get; set; }

        public bool EndedAt(DateTimeOffset now) => now - Renewed >= Lease || (Lost is { } lost && now - lost >= Grace);
    }
}
