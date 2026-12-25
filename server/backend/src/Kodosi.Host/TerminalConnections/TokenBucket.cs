namespace Kodosi.TerminalConnections;

internal struct TokenBucket(double burst, double eachSecond, TimeProvider clock)
{
    private readonly double burst = burst;
    private readonly double eachSecond = eachSecond;
    private readonly TimeProvider clock = clock;
    private double tokens = burst;
    private long last = clock.GetTimestamp();

    public bool TryTake(int cost)
    {
        var now = clock.GetTimestamp();
        tokens = Math.Min(burst, tokens + clock.GetElapsedTime(last, now).TotalSeconds * eachSecond);
        last = now;
        if (tokens < cost) return false;
        tokens -= cost;
        return true;
    }
}
