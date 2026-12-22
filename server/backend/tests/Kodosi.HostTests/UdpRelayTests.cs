using System.Buffers.Binary;
using System.Diagnostics.Metrics;
using System.Net;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Text;
using Kodosi.Security;
using Kodosi.TerminalConnections;
using Microsoft.Extensions.DependencyInjection;
using Microsoft.Extensions.Logging.Abstractions;
using Xunit;

namespace Kodosi.HostTests;

public sealed class UdpRelayTests : IAsyncDisposable
{
    private readonly ManualClock clock = new();
    private readonly ServiceProvider services = new ServiceCollection().AddMetrics().BuildServiceProvider();
    private readonly UdpRelay relay;
    private readonly CancellationTokenSource stop = new();
    private readonly Socket server = UdpRelay.Open(0);
    private readonly RelayAllocations allocations;
    private readonly Task running;

    public UdpRelayTests()
    {
        allocations = new RelayAllocations(clock);
        var metrics = new ServerMetrics(services.GetRequiredService<IMeterFactory>(), new ConnectionDirectory(clock), new DeviceSessions(clock));
        relay = new UdpRelay(new RelaySettings("127.0.0.1", 0), allocations, metrics, clock, NullLogger<UdpRelay>.Instance);
        running = relay.RunAsync(server, stop.Token);
    }

    private IPEndPoint Relay => new(IPAddress.Loopback, ((IPEndPoint)server.LocalEndPoint!).Port);

    [Fact]
    public async Task ADeviceLearnsItsPublicAddressFromTheServer()
    {
        using var device = Device();
        var request = new byte[20];
        request[1] = 0x01;
        BinaryPrimitives.WriteUInt32BigEndian(request.AsSpan(4), 0x2112A442);
        RandomNumberGenerator.Fill(request.AsSpan(8));
        await device.SendToAsync(request, Relay);
        var answer = await ReceiveAsync(device);
        Assert.Equal([0x01, 0x01], answer[..2]);
        Assert.Equal(request[4..], answer[4..20]);
        Assert.Equal(0x0020, BinaryPrimitives.ReadUInt16BigEndian(answer.AsSpan(20)));
        Assert.Equal(0x01, answer[25]);
        var port = BinaryPrimitives.ReadUInt16BigEndian(answer.AsSpan(26)) ^ 0x2112;
        var address = new IPAddress(answer[28..32].Select((octet, at) => (byte)(octet ^ request[4 + at])).ToArray());
        Assert.Equal(device.LocalEndPoint, new IPEndPoint(address, port));
    }

    [Fact]
    public async Task TheRelayAcknowledgesBothSlotsAndForwardsTheirPackets()
    {
        var allocation = allocations.Open();
        using var first = Device(); using var second = Device();
        await BindAsync(first, allocation, 0);
        await BindAsync(second, allocation, 1);
        await first.SendToAsync(Data(allocation, "hello"), Relay);
        Assert.Equal(Data(allocation, "hello"), await ReceiveAsync(second));
        await second.SendToAsync(Data(allocation, "back"), Relay);
        Assert.Equal(Data(allocation, "back"), await ReceiveAsync(first));
    }

    [Fact]
    public void OnlyTheTwoBoundSlotsHaveRecipientsUntilTheAllocationCloses()
    {
        var allocation = allocations.Open();
        var first = new IPEndPoint(IPAddress.Loopback, 40001).Serialize();
        var second = new IPEndPoint(IPAddress.Loopback, 40002).Serialize();
        var stranger = new IPEndPoint(IPAddress.Loopback, 40003).Serialize();
        var now = clock.GetUtcNow().ToUnixTimeMilliseconds();
        for (var i = 0; i < 12; i++)
            Assert.False(relay.TryBind(Bind(allocation, 0, now, allocation.Secrets[1]), stranger));
        Assert.False(relay.TryBind(Bind(allocation, 0, now - (long)TimeSpan.FromMinutes(2).TotalMilliseconds), stranger));
        var bind = Bind(allocation, 0, now);
        Assert.True(relay.TryBind(bind, first));
        Assert.False(relay.TryBind(bind, stranger));
        Assert.True(relay.TryBind(Bind(allocation, 1, now), second));

        var data = Data(allocation, "back");
        Assert.Equal(first, relay.Recipient(data, second));
        Assert.Null(relay.Recipient(data, stranger));
        allocations.Close(allocation.Id);
        Assert.Null(relay.Recipient(data, second));
    }

    [Fact]
    public void SourceLimitAndBindBudgetBoundOneFlooderWithoutBlockingOthers()
    {
        var limit = new SourceLimit(burst: 10, eachSecond: 2, clock);
        var flood = new IPEndPoint(IPAddress.Loopback, 40001).Serialize();
        // The process chooses its hash seed. Different addresses can share a bucket.
        var other = Enumerable.Range(1, 254)
            .Select(i => new IPEndPoint(IPAddress.Parse($"2001:db8::{i:x}"), 40002).Serialize())
            .First(address => SourceLimit.Shard(address) != SourceLimit.Shard(flood));
        for (var i = 0; i < 10; i++) Assert.True(limit.TryTake(flood));
        Assert.False(limit.TryTake(flood));
        Assert.False(limit.TryTake(new IPEndPoint(IPAddress.Loopback, 40003).Serialize()));
        Assert.True(limit.TryTake(other));
        clock.Advance(TimeSpan.FromSeconds(1));
        Assert.True(limit.TryTake(flood));

        var allocation = new Allocation(1, clock);
        for (var i = 0; i < 10; i++) Assert.True(allocation.MayBind());
        Assert.False(allocation.MayBind());
        clock.Advance(TimeSpan.FromSeconds(1));
        Assert.True(allocation.MayBind());
    }

    public async ValueTask DisposeAsync()
    {
        await stop.CancelAsync();
        try { await running; } catch (OperationCanceledException) { }
        server.Dispose();
        relay.Dispose();
        stop.Dispose();
        await services.DisposeAsync();
    }

    private async Task BindAsync(Socket device, Allocation allocation, int slot)
    {
        var bind = Bind(allocation, slot, clock.GetUtcNow().ToUnixTimeMilliseconds());
        await device.SendToAsync(bind, Relay);
        Assert.Equal((byte[])[UdpRelay.Bound, .. bind[1..UdpRelay.BoundBytes]], await ReceiveAsync(device));
    }

    private static Socket Device()
    {
        var socket = new Socket(AddressFamily.InterNetwork, SocketType.Dgram, ProtocolType.Udp);
        socket.Bind(new IPEndPoint(IPAddress.Loopback, 0));
        return socket;
    }

    private static async Task<byte[]> ReceiveAsync(Socket socket)
    {
        var buffer = new byte[2048];
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(TestContext.Current.CancellationToken);
        deadline.CancelAfter(TimeSpan.FromSeconds(5));
        var received = await socket.ReceiveFromAsync(buffer, SocketFlags.None, new IPEndPoint(IPAddress.Any, 0), deadline.Token);
        return buffer[..received.ReceivedBytes];
    }

    private static byte[] Header(byte kind, Allocation allocation, int length)
    {
        var packet = new byte[length];
        packet[0] = kind;
        Span<byte> id = stackalloc byte[sizeof(ulong)];
        BinaryPrimitives.WriteUInt64BigEndian(id, allocation.Id);
        id[1..].CopyTo(packet.AsSpan(1));
        return packet;
    }

    private static byte[] Data(Allocation allocation, string text)
    {
        var packet = Header(UdpRelay.Data, allocation, UdpRelay.HeaderBytes + Encoding.UTF8.GetByteCount(text));
        Encoding.UTF8.GetBytes(text, packet.AsSpan(UdpRelay.HeaderBytes));
        return packet;
    }

    private static byte[] Bind(Allocation allocation, int slot, long time, byte[]? secret = null)
    {
        var packet = Header(UdpRelay.Bind, allocation, UdpRelay.BindBytes);
        packet[UdpRelay.HeaderBytes] = (byte)slot;
        BinaryPrimitives.WriteInt64BigEndian(packet.AsSpan(UdpRelay.HeaderBytes + 1), time);
        HMACSHA256.HashData(secret ?? allocation.Secrets[slot], packet.AsSpan(..^UdpRelay.MacBytes)).AsSpan(..UdpRelay.MacBytes)
            .CopyTo(packet.AsSpan(^UdpRelay.MacBytes..));
        return packet;
    }
}
