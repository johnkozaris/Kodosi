namespace Kodosi.Push;

// How many pushes each account had in the last hour, and when one last made a sound. `SessionAlerts` holds the lock.
internal sealed class PushRate
{
    internal const int MostEachHour = 120;
    internal static readonly TimeSpan Hour = TimeSpan.FromHours(1);
    private static readonly TimeSpan SoundSpacing = TimeSpan.FromSeconds(30);
    private readonly Dictionary<Guid, Queue<DateTimeOffset>> sent = [];
    private readonly Dictionary<Guid, DateTimeOffset> sounded = [];

    public int Left(Guid ownerId, DateTimeOffset now)
    {
        if (!sent.TryGetValue(ownerId, out var times)) return MostEachHour;
        DropOld(times, now);
        return MostEachHour - times.Count;
    }

    public bool Quiet(Guid ownerId, DateTimeOffset now) => sounded.TryGetValue(ownerId, out var last) && now - last < SoundSpacing;

    public void Sent(Guid ownerId, DateTimeOffset at, bool sound)
    {
        if (!sent.TryGetValue(ownerId, out var times)) sent[ownerId] = times = new Queue<DateTimeOffset>();
        times.Enqueue(at);
        if (sound) sounded[ownerId] = at;
    }

    public void ForgetOld(DateTimeOffset now)
    {
        foreach (var (ownerId, times) in sent)
        {
            DropOld(times, now);
            if (times.Count == 0) sent.Remove(ownerId);
        }
        foreach (var (ownerId, at) in sounded)
            if (now - at >= SoundSpacing) sounded.Remove(ownerId);
    }

    private static void DropOld(Queue<DateTimeOffset> times, DateTimeOffset now)
    {
        while (times.TryPeek(out var oldest) && now - oldest >= Hour) times.Dequeue();
    }
}
