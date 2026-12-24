namespace Kodosi.TerminalConnections;

// Every change that takes device approval or session access away commits first, and then counts here inside the lock of the
// directory. Registration and open skip their second database check only while the count stands still.
internal sealed class Revocations
{
    private const int Stripes = 1024;
    private readonly long[] devices = new long[Stripes];
    private readonly long[] sessions = new long[Stripes];
    private long all;

    public long OfDevices(Guid userId) => Volatile.Read(ref all) + Volatile.Read(ref devices[Stripe(userId)]);

    public long OfSession(Guid userId, Guid sessionId) => OfDevices(userId) + Volatile.Read(ref sessions[Stripe(sessionId)]);

    public void CountDevice(Guid userId) => Interlocked.Increment(ref devices[Stripe(userId)]);

    public void CountSession(Guid sessionId) => Interlocked.Increment(ref sessions[Stripe(sessionId)]);

    public void CountAll() => Interlocked.Increment(ref all);

    private static int Stripe(Guid id) => (int)((uint)id.GetHashCode() & (Stripes - 1));
}
