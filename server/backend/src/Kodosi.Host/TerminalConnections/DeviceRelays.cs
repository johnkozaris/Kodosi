namespace Kodosi.TerminalConnections;

// Two devices with a pipe between them, whichever of them watches.
internal readonly record struct DevicePair((Guid User, string Device) First, (Guid User, string Device) Second)
{
    public static DevicePair Of(Pipe pipe)
    {
        var (viewer, host) = ((pipe.Viewer.UserId, pipe.Viewer.DeviceId), (pipe.Host.UserId, pipe.Host.DeviceId));
        var order = viewer.UserId.CompareTo(host.UserId);
        if (order == 0) order = string.CompareOrdinal(viewer.DeviceId, host.DeviceId);
        return order <= 0 ? new DevicePair(viewer, host) : new DevicePair(host, viewer);
    }

    public bool IsOneDevice => First == Second;

    public int SlotOf(DeviceConnection end) => (end.UserId, end.DeviceId) == First ? 0 : 1;
}

// The UDP relay that all pipes between two devices share. The lock of the directory guards it.
internal sealed class DeviceRelays(TimeProvider clock)
{
    internal static readonly TimeSpan Grace = TimeSpan.FromSeconds(30);
    private readonly Dictionary<DevicePair, PairRelay> relays = [];

    public RelayAllocations Allocations { get; } = new(clock);

    public Allocation Open(DevicePair pair)
    {
        if (!relays.TryGetValue(pair, out var relay)) relays[pair] = relay = new PairRelay(Allocations.Open());
        relay.IdleSince = null;
        return relay.Allocation;
    }

    // There is a pipe between the two again.
    public void Keep(DevicePair pair)
    {
        if (relays.TryGetValue(pair, out var relay)) relay.IdleSince = null;
    }

    // One of their pipes closed. The relay goes after the grace, unless another one is still open or comes until then.
    public void Rest(DevicePair pair, Func<bool> hasPipes)
    {
        if (relays.TryGetValue(pair, out var relay) && !hasPipes()) relay.IdleSince = clock.GetUtcNow();
    }

    public void Sweep()
    {
        var now = clock.GetUtcNow();
        foreach (var (pair, relay) in relays)
        {
            if (relay.IdleSince is not { } idle || now - idle < Grace) continue;
            relays.Remove(pair);
            Allocations.Close(relay.Allocation.Id);
        }
    }

    public void Clear()
    {
        relays.Clear();
        Allocations.Clear();
    }

    private sealed class PairRelay(Allocation allocation)
    {
        public Allocation Allocation { get; } = allocation;
        public DateTimeOffset? IdleSince { get; set; }
    }
}
