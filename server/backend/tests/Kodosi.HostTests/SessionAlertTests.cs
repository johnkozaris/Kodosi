using System.Threading.Channels;
using Kodosi.Data;
using Kodosi.Push;
using Kodosi.TerminalConnections;
using Microsoft.Extensions.Logging.Abstractions;
using Xunit;

namespace Kodosi.HostTests;

public sealed class SessionAlertTests
{
    private readonly ManualClock clock = new();
    private ConnectionDirectory directory;
    private SessionAlerts alerts;
    private readonly Guid owner = Guid.CreateVersion7();

    public SessionAlertTests()
    {
        directory = new ConnectionDirectory(clock);
        alerts = new SessionAlerts(directory, clock, NullLogger<SessionAlerts>.Instance);
        alerts.Follow();
    }

    private DeviceConnection Connect(string device, bool hosts = false)
    {
        var connection = new DeviceConnection(new FakeSocket(), owner, device, directory.Relays, clock, hosts);
        directory.Register(connection);
        directory.Ready(connection);
        return connection;
    }

    private Session Hosted(DeviceConnection host, Session? session = null)
    {
        session ??= new Session { Id = Guid.CreateVersion7(), IncarnationId = Guid.CreateVersion7() };
        directory.Host(host, session);
        return session;
    }

    private void Report(DeviceConnection host, Session session, string state, bool attention = true, string? kind = null) =>
        directory.Share(host, session.Id, session.IncarnationId, new SessionStatus("claude", state, kind, 1, attention ? true : null));

    private List<PushNotice> After(TimeSpan time)
    {
        clock.Advance(time);
        List<PushWork> queued = [];
        alerts.QueueDue(work => { queued.Add(work); return true; });
        List<PushNotice> notices = [];
        foreach (var work in queued)
        {
            var selected = alerts.Take(work, hasDevices: true);
            foreach (var notice in selected) alerts.RecordDelivery(notice, Delivered.Sent, wholeList: false);
            notices.AddRange(selected);
            alerts.Finish(work);
        }
        return notices;
    }

    private static PushAlert Alert(List<PushNotice> notices) => Assert.Single(notices).Alert!;

    private List<PushRecord> Restart()
    {
        var saved = alerts.TakeUnsaved().Values.OfType<PushRecord>().ToList();
        alerts.Unfollow();
        directory = new ConnectionDirectory(clock);
        alerts = new SessionAlerts(directory, clock, NullLogger<SessionAlerts>.Instance);
        alerts.Follow();
        return saved;
    }

    private static Guid[] Withdrawn(List<PushNotice> notices)
    {
        var notice = Assert.Single(notices);
        Assert.Null(notice.Alert);
        return [.. notice.Pushed.Select(x => x.SessionId)];
    }

    [Fact]
    public async Task APersonReturningOnAnotherDeviceStopsTheQueuedAlertAndAWithdrawalSurvivesAFullQueue()
    {
        await using var computer = Connect("computer", hosts: true);
        await using var phone = Connect("phone");
        var session = Hosted(computer);
        Report(computer, session, "blocked");
        clock.Advance(SessionAlerts.Delay);
        var lane = Channel.CreateBounded<PushWork>(1);
        alerts.QueueDue(lane.Writer.TryWrite);
        Assert.True(lane.Reader.TryRead(out var work));
        directory.Present(phone, Presence.Here);
        Assert.Empty(alerts.Take(work, hasDevices: true));
        alerts.Finish(work);
        Assert.Empty(alerts.TakeUnsaved());
        directory.Present(phone, Presence.Away);
        Assert.True(Alert(After(SessionAlerts.Delay)).Sound);
        Report(computer, session, "blocked", attention: false);
        alerts.QueueDue(_ => false);
        Assert.Empty(Withdrawn(After(TimeSpan.Zero)));
        Assert.Empty(After(TimeSpan.Zero));
    }

    [Fact]
    public async Task AStatusThatTheOwnerDidNotSeeIsPushedThirtySecondsLaterOnlyWhileTheOwnerIsAway()
    {
        await using var computer = Connect("computer", hosts: true);
        var session = Hosted(computer);
        directory.Present(computer, Presence.Kodosi);
        Report(computer, session, "done");
        Assert.Empty(After(SessionAlerts.Delay));
        directory.Present(computer, Presence.Here);
        Report(computer, session, "error");
        Assert.Empty(After(SessionAlerts.Delay));
        directory.Present(computer, Presence.Away);
        Report(computer, session, "done");
        clock.Advance(SessionAlerts.Delay - TimeSpan.FromSeconds(1));
        directory.Present(computer, Presence.Here);
        Assert.Empty(After(TimeSpan.FromSeconds(1)));
        directory.Present(computer, Presence.Away);
        Assert.Empty(After(SessionAlerts.Delay));

        Report(computer, session, "blocked", kind: "permission");
        Assert.Empty(After(SessionAlerts.Delay - TimeSpan.FromSeconds(1)));
        Report(computer, session, "blocked", kind: "question");
        Assert.Empty(After(TimeSpan.FromSeconds(1)));
        var notice = Assert.Single(After(SessionAlerts.Delay));
        Assert.Equal(owner, notice.OwnerId);
        Assert.Equal(new PushAlert(session.Id, new SessionStatus("claude", "blocked", "question", 1, true), Sound: true, Waits: 1), notice.Alert);
        Assert.Equal([session.Id], notice.Pushed.Select(x => x.SessionId));
        Assert.Empty(After(SessionAlerts.Delay));
    }

    [Fact]
    public async Task APushFromBeforeARestartOfTheServerIsNotSentAgainButANewStateIs()
    {
        var computer = Connect("computer", hosts: true);
        var waiting = Hosted(computer); var seen = Hosted(computer);
        Report(computer, waiting, "blocked");
        Report(computer, seen, "done");
        Assert.Equal(2, After(SessionAlerts.Delay).Count(notice => notice.Alert is not null));
        await computer.DisposeAsync();
        var saved = Restart();

        await using var again = Connect("computer", hosts: true);
        Hosted(again, waiting); Hosted(again, seen);
        Report(again, seen, "done", attention: false);
        alerts.Restore(saved);
        Assert.Equal([waiting.Id], Withdrawn(After(TimeSpan.Zero)));
        Assert.Equal([seen.Id], alerts.TakeUnsaved().Keys);
        Report(again, waiting, "blocked");
        Assert.Empty(After(SessionAlerts.Delay));
        Report(again, waiting, "done");
        Assert.Empty(Withdrawn(After(TimeSpan.Zero)));
        var alert = Alert(After(SessionAlerts.Delay));
        Assert.Equal((waiting.Id, "done"), (alert.SessionId, alert.Status.State));
    }

    [Fact]
    public async Task APushIsWithdrawnWhenItsSessionIsSeenChangesOrEndsButNotWhenItsHostDisconnects()
    {
        var computer = Connect("computer", hosts: true);
        var seen = Hosted(computer); var changed = Hosted(computer); var closed = Hosted(computer); var ended = Hosted(computer);
        foreach (var session in new[] { seen, changed, closed, ended })
        {
            Report(computer, session, "blocked");
            Assert.Equal(session.Id, Alert(After(SessionAlerts.Delay)).SessionId);
        }

        Report(computer, seen, "blocked", attention: false);
        Assert.Equal([ended.Id, closed.Id, changed.Id], Withdrawn(After(TimeSpan.Zero)));
        Report(computer, changed, "working", attention: false);
        Assert.Equal([ended.Id, closed.Id], Withdrawn(After(TimeSpan.Zero)));
        directory.Unhost(computer, closed.Id);
        Assert.Equal([ended.Id], Withdrawn(After(TimeSpan.Zero)));
        directory.Remove(computer);
        await computer.DisposeAsync();
        Assert.Empty(After(TimeSpan.Zero));
        directory.RemoveSession(ended.Id, owner);
        Assert.Empty(Withdrawn(After(TimeSpan.Zero)));
    }

    [Fact]
    public async Task APersonGetsAtMostAHundredAndTwentyPushesAnHourAndWithdrawalsDoNotCount()
    {
        await using var computer = Connect("computer", hosts: true);
        var sessions = Enumerable.Range(0, SessionAlerts.MostEachHour + 1).Select(_ => Hosted(computer)).ToArray();
        int Wait(IEnumerable<Session> some)
        {
            var pushed = 0;
            foreach (var group in some.Chunk(SessionAlerts.MostListed))
            {
                foreach (var session in group) Report(computer, session, "blocked");
                pushed += After(SessionAlerts.Delay).Count(x => x.Alert is not null);
                foreach (var session in group) Report(computer, session, "working", attention: false);
            }
            return pushed;
        }
        var half = SessionAlerts.MostEachHour / 2;
        Assert.Equal(half, Wait(sessions[..half]));
        Assert.Equal(half, Wait(sessions[half..^1]));
        Assert.Equal(0, Wait(sessions[^1..]));
        clock.Advance(SessionAlerts.Hour);
        Assert.Equal(1, Wait(sessions[^1..]));
    }
}
