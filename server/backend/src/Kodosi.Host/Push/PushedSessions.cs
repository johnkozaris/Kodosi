using Kodosi.TerminalConnections;

namespace Kodosi.Push;

internal sealed record Pushed(SessionStatus Status, DateTimeOffset At);

// The sessions that the phones of each account show a push of, and what the database still has to hear of them.
// The lock of the alerts guards it.
internal sealed class PushedSessions
{
    private const int MostRemembered = 65_536;
    private readonly Dictionary<Guid, Dictionary<Guid, Pushed>> pushed = [];
    private readonly Dictionary<Guid, PushRecord?> unsaved = [];
    private int remembered;

    public IEnumerable<(Guid OwnerId, Guid SessionId, Pushed Push)> All
    {
        get
        {
            foreach (var (ownerId, sessions) in pushed)
                foreach (var (sessionId, push) in sessions) yield return (ownerId, sessionId, push);
        }
    }

    public IEnumerable<KeyValuePair<Guid, Pushed>> Of(Guid ownerId) => pushed.GetValueOrDefault(ownerId)?.AsEnumerable() ?? [];

    public Pushed? Of(Guid ownerId, Guid sessionId) => pushed.GetValueOrDefault(ownerId)?.GetValueOrDefault(sessionId);

    // False when the phones show one of this session already.
    public bool Add(Guid ownerId, Guid sessionId, Pushed push)
    {
        if (!pushed.TryGetValue(ownerId, out var sessions)) pushed[ownerId] = sessions = [];
        if (!sessions.TryAdd(sessionId, push)) return false;
        remembered++;
        return true;
    }

    public void Replace(Guid ownerId, Guid sessionId, Pushed push)
    {
        if (!Add(ownerId, sessionId, push)) pushed[ownerId][sessionId] = push;
        if (remembered <= MostRemembered) return;
        var oldest = All.MinBy(x => x.Push.At);
        Forget(oldest.OwnerId, oldest.SessionId);
    }

    public void Forget(Guid ownerId, Guid sessionId)
    {
        if (!pushed.TryGetValue(ownerId, out var sessions) || !sessions.Remove(sessionId)) return;
        Erase(sessionId);
        remembered--;
        if (sessions.Count == 0) pushed.Remove(ownerId);
    }

    public void Save(Guid ownerId, Guid sessionId)
    {
        if (Of(ownerId, sessionId) is { } push) unsaved[sessionId] = new PushRecord(ownerId, sessionId, push.Status, push.At);
    }

    public void Erase(Guid sessionId) => unsaved[sessionId] = null;

    public Dictionary<Guid, PushRecord?> TakeUnsaved()
    {
        Dictionary<Guid, PushRecord?> taken = new(unsaved);
        unsaved.Clear();
        return taken;
    }

    // What changed since then counts more than what comes back.
    public void SaveLater(IReadOnlyDictionary<Guid, PushRecord?> records)
    {
        foreach (var (sessionId, record) in records) unsaved.TryAdd(sessionId, record);
    }
}
