using Kodosi.Data;
using Kodosi.TerminalConnections;
using Microsoft.Extensions.Configuration;
using Microsoft.Extensions.Hosting;
using Microsoft.Extensions.Logging.Abstractions;
using Xunit;

namespace Kodosi.HostTests;

public sealed class ConnectionLeaseTests(PostgresFixture postgres)
{
    private static DatabaseConnection Database(string connection) => DatabaseConnection.From(new ConfigurationBuilder()
        .AddInMemoryCollection(new Dictionary<string, string?> { ["ConnectionStrings:Kodosi"] = connection }).Build());

    private static ConnectionLease Lease(string connection, TimeProvider? clock = null) =>
        new(Database(connection), new ConnectionDirectory(TimeProvider.System), new Lifetime(), clock ?? TimeProvider.System, NullLogger<ConnectionLease>.Instance) { AcquireWait = TimeSpan.Zero };

    [Fact]
    public async Task OneProcessHoldsTheLeaseAndTheNextStartGetsItWhenTheHolderEnds()
    {
        var ct = TestContext.Current.CancellationToken;
        var connection = await postgres.CreateDatabaseAsync(ct);
        await using var second = Lease(connection);
        await using (var first = Lease(connection))
        {
            await first.AcquireAsync(ct);
            Assert.True(first.Held);
            var refused = await Assert.ThrowsAsync<InvalidOperationException>(() => second.AcquireAsync(ct));
            Assert.Equal("Another Kodosi backend owns the terminal connection lease.", refused.Message);
            Assert.False(second.Held);
        }
        await second.AcquireAsync(ct);
        Assert.True(second.Held);
    }

    [Fact]
    public async Task StoppingDuringAProbeReleasesTheLeaseForTheNextHost()
    {
        var ct = TestContext.Current.CancellationToken;
        var connection = await postgres.CreateDatabaseAsync(ct);
        var clock = new ManualClock();
        for (var i = 0; i < 5; i++)
        {
            await using var host = Lease(connection, clock);
            await host.StartAsync(ct);
            Assert.True(host.Held);
            clock.Advance(ConnectionLease.ProbeInterval);
            await Task.WhenAll(host.StopAsync(ct), host.StopAsync(ct));
            Assert.False(host.Held);
        }
    }

    private sealed class Lifetime : IHostApplicationLifetime
    {
        public CancellationToken ApplicationStarted => CancellationToken.None;
        public CancellationToken ApplicationStopping => CancellationToken.None;
        public CancellationToken ApplicationStopped => CancellationToken.None;
        public void StopApplication() { }
    }
}
