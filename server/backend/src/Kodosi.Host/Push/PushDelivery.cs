using System.Buffers;
using System.Buffers.Text;
using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using Kodosi.Data;

namespace Kodosi.Push;

internal enum Delivered { Sent, Gone, Retry, Refused, Unknown }

internal readonly record struct Delivery(Delivered Outcome, string Detail = "")
{
    public static Delivery Interrupted(Exception error, bool attemptedAlert)
    {
        var beforeSend = error is HttpRequestException
        {
            HttpRequestError: HttpRequestError.NameResolutionError or HttpRequestError.SecureConnectionError or HttpRequestError.ProxyTunnelError
        };
        return new(attemptedAlert && !beforeSend ? Delivered.Unknown : Delivered.Retry, error.GetType().Name);
    }
}

internal interface IPushService
{
    // Resolve the recipient and notice only once the provider is ready to submit.
    Task<Delivery?> SendAsync(PushToken token, Func<Task<PushNotice?>> current, CancellationToken ct);
}

internal sealed partial class PushDelivery(IServiceScopeFactory scopes, SessionAlerts alerts, PushSettings settings, IHttpClientFactory http, TimeProvider clock,
    ILogger<PushDelivery> logger)
{
    internal const int Attempts = 3;
    internal static readonly TimeSpan BackgroundSpacing = TimeSpan.FromMinutes(10);
    private readonly Dictionary<string, IPushService> services = Services(settings, http, clock);
    private readonly Lock sync = new();
    private readonly Dictionary<string, Background> backgrounds = new(StringComparer.Ordinal);

    public async Task DeliverAsync(PushWork work, CancellationToken ct)
    {
        List<PushToken> owned;
        await using (var scope = scopes.CreateAsyncScope())
            owned = await scope.ServiceProvider.GetRequiredService<PushTokens>().TargetsAsync(work, ct);
        var sending = owned.Where(token => services.ContainsKey(token.Platform)).ToList();
        var notices = alerts.Take(work, sending.Count > 0);
        if (notices.Count == 0) return;
        await Task.WhenAll(sending.Select(token => DeliverToAsync(token, notices, ct)));
    }

    private async Task DeliverToAsync(PushToken token, List<PushNotice> notices, CancellationToken ct)
    {
        await using var scope = scopes.CreateAsyncScope();
        var tokens = scope.ServiceProvider.GetRequiredService<PushTokens>();
        foreach (var notice in notices)
        {
            if (await SendAsync(tokens, token, notice, ct) is not { } sent) continue;
            if (sent == Delivered.Gone)
            {
                await tokens.RemoveAsync(token, ct);
                return;
            }
            if (token.Platform == "fcm") return;
        }
    }

    private async Task<Delivered?> SendAsync(PushTokens tokens, PushToken token, PushNotice notice, CancellationToken ct)
    {
        for (var attempt = 1; ; attempt++)
        {
            async Task<PushNotice?> CurrentAsync()
            {
                if (!await tokens.IsCurrentAsync(token, ct) || alerts.Current(notice) is not { } current) return null;
                if (attempt == 1 && current.Alert is null && token.Platform == "apns" && !TakeWithdrawal(token.DeviceId, current)) return null;
                notice = current;
                return current;
            }

            if (await services[token.Platform].SendAsync(token, CurrentAsync, ct) is not { } delivery) return null;
            if (delivery.Outcome != Delivered.Retry || attempt == Attempts)
                alerts.RecordDelivery(notice, delivery.Outcome, token.Platform == "fcm");
            if (delivery.Outcome == Delivered.Sent && token.Platform == "apns") Got(token.DeviceId, notice);
            if (delivery.Outcome == Delivered.Unknown) Unconfirmed(logger, token.Platform, delivery.Detail);
            if (delivery.Outcome == Delivered.Refused) Refused(logger, token.Platform, delivery.Detail);
            if (delivery.Outcome != Delivered.Retry) return delivery.Outcome;
            if (attempt == Attempts)
            {
                NotTaken(logger, token.Platform, Attempts, delivery.Detail);
                return delivery.Outcome;
            }
            await Task.Delay(TimeSpan.FromSeconds(1 << (attempt - 1)), clock, ct);
        }
    }

    internal void QueueWithdrawals(Func<PushWork, bool> enqueue)
    {
        lock (sync)
        {
            var now = clock.GetUtcNow();
            foreach (var (deviceId, background) in backgrounds)
            {
                if (background.Sent is { } sent && now - sent < BackgroundSpacing) continue;
                if (background.HeldFor is { } ownerId)
                {
                    if (enqueue(new PushWork(ownerId, [], deviceId))) background.HeldFor = null;
                }
                else if (now - background.Got >= BackgroundSpacing) backgrounds.Remove(deviceId);
            }
        }
    }

    private bool TakeWithdrawal(string deviceId, PushNotice notice)
    {
        lock (sync)
        {
            var now = clock.GetUtcNow();
            if (!backgrounds.TryGetValue(deviceId, out var background)) backgrounds[deviceId] = background = new Background();
            if (background.Pushed?.SequenceEqual(notice.Pushed.Select(x => x.SessionId)) == true)
            {
                background.HeldFor = null;
                return false;
            }
            if (notice.Clears)
            {
                background.HeldFor = null;
                return true;
            }
            if (background.Sent is { } sent && now - sent < BackgroundSpacing)
            {
                background.HeldFor = notice.OwnerId;
                return false;
            }
            background.Sent = now;
            return true;
        }
    }

    private void Got(string deviceId, PushNotice notice)
    {
        lock (sync)
        {
            if (!backgrounds.TryGetValue(deviceId, out var background)) backgrounds[deviceId] = background = new Background();
            background.Pushed = [.. notice.Pushed.Select(x => x.SessionId)];
            background.Got = clock.GetUtcNow();
            if (notice.Alert is not null) background.HeldFor = null;
        }
    }

    private static Dictionary<string, IPushService> Services(PushSettings settings, IHttpClientFactory http, TimeProvider clock)
    {
        var services = new Dictionary<string, IPushService>(StringComparer.Ordinal);
        if (settings.Apns is { } apple) services["apns"] = new Apns(apple, http, clock);
        if (settings.Fcm is { } google) services["fcm"] = new Fcm(google, http, clock);
        return services;
    }

    private sealed class Background
    {
        public List<Guid>? Pushed { get; set; }
        public DateTimeOffset Got { get; set; }
        public DateTimeOffset? Sent { get; set; }
        public Guid? HeldFor { get; set; }
    }

    [LoggerMessage(Level = LogLevel.Warning, Message = "{Platform} did not confirm a push notification: {Detail}")]
    private static partial void Unconfirmed(ILogger logger, string platform, string detail);

    [LoggerMessage(Level = LogLevel.Warning, Message = "{Platform} refused a push notification: {Detail}")]
    private static partial void Refused(ILogger logger, string platform, string detail);

    [LoggerMessage(Level = LogLevel.Warning, Message = "{Platform} did not take a push notification in {Attempts} attempts: {Detail}")]
    private static partial void NotTaken(ILogger logger, string platform, int attempts, string detail);
}

internal static class PushJson
{
    public static byte[] Written(Action<Utf8JsonWriter> write)
    {
        var buffer = new ArrayBufferWriter<byte>();
        using (var json = new Utf8JsonWriter(buffer)) write(json);
        return buffer.WrittenSpan.ToArray();
    }

    public static ByteArrayContent Content(byte[] json) =>
        new(json) { Headers = { ContentType = new MediaTypeHeaderValue("application/json") } };

    public static string Signed(byte[] header, byte[] claims, Func<byte[], byte[]> sign)
    {
        var unsigned = $"{Base64Url.EncodeToString(header)}.{Base64Url.EncodeToString(claims)}";
        return $"{unsigned}.{Base64Url.EncodeToString(sign(Encoding.ASCII.GetBytes(unsigned)))}";
    }

    public static string? Text(JsonElement value, string name) =>
        value.ValueKind == JsonValueKind.Object && value.TryGetProperty(name, out var field) && field.ValueKind == JsonValueKind.String
            ? field.GetString() : null;
}
