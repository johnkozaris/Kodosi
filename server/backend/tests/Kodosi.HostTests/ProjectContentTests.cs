using System.Security.Cryptography;
using System.Text.Json;
using Kodosi.Data;
using Kodosi.Projects;
using Kodosi.Plans;
using Kodosi.Security;
using Kodosi.TerminalConnections;
using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Diagnostics;
using Xunit;

namespace Kodosi.HostTests;

public sealed class ProjectContentTests(PostgresFixture postgres)
{
    [Fact]
    public async Task UpgradingRetiresDosiOnlyWhenTheOwnersIdentityChanged()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var db = store.Db;
        var reset = await store.UserAsync("reset");
        var linked = await store.UserAsync("linked");

        async Task<Guid> CreateAsync(TestUser owner, bool dosi)
        {
            var project = Guid.CreateVersion7();
            await store.Projects.CreateAsync(owner.User.Id, new(project, dosi ? "Dosi" : "Launch", Dosi: dosi), ct);
            await store.Projects.StoreKeysAsync(project, owner.Approved, InitialKeys(project, owner), ct);
            var message = Guid.CreateVersion7();
            await store.Projects.PutContentAsync(project, message, owner.Approved, Item(project, message, "message", 0, owner), ct);
            return project;
        }

        var old = await CreateAsync(reset, true);
        var visible = await CreateAsync(reset, false);
        var kept = await CreateAsync(linked, true);
        reset.Device.Revoked = linked.Device.Revoked = true;
        reset.User.IdentityIncarnationId = Guid.CreateVersion7();
        db.Devices.AddRange(
            new Device { UserId = reset.User.Id, Id = "new-root", SignerDeviceId = "new-root", Revoked = true },
            new Device { UserId = reset.User.Id, Id = "new-device", SignerDeviceId = "new-root" },
            new Device { UserId = linked.User.Id, Id = "other-device", SignerDeviceId = linked.Device.Id });
        await db.SaveChangesAsync(ct);
        db.ChangeTracker.Clear();

        await db.Database.MigrateAsync("20261216162748_KeepSpeechSettingsPrivate", ct);
        await DatabaseSetup.MigrateAsync(db, ct);
        await store.RefusedAsync(404, () => store.Projects.KeyHistoryAsync(old, reset.User.Id, 0, ct));
        await store.Projects.CreateAsync(reset.User.Id, new(Guid.CreateVersion7(), "Dosi", Dosi: true), ct);
        Assert.Equal(new[] { visible, kept }.Order(), (await db.ProjectItems.Select(x => x.ProjectId).ToListAsync(ct)).Order());
        await store.RefusedAsync(409, () => store.Projects.CreateAsync(linked.User.Id, new(Guid.CreateVersion7(), "Dosi", Dosi: true), ct));
    }

    [Fact]
    public async Task SignedContentKeepsOneOrderedHistoryAndRejectsStaleTaskUpdates()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice");
        var project = Guid.CreateVersion7(); var task = Guid.CreateVersion7();
        await store.Projects.CreateAsync(alice.User.Id, new(project, "Workspace"), ct);
        await store.Projects.StoreKeysAsync(project, alice.Approved, InitialKeys(project, alice), ct);
        ProjectService.ContentWrite Content(long expected, string kind="task") {
            var bytes = JsonSerializer.SerializeToUtf8Bytes(new { roomId=project,id=task,kind,version=expected+1,
                keyVersion=1,epoch=1,authorId=alice.User.Id,deviceId=alice.Device.Id,
                nonce=Convert.ToBase64String(new byte[12]),ciphertext=Convert.ToBase64String(new byte[20]) },TestJson.Options);
            return new(expected,alice.Device.Id,Convert.ToBase64String(bytes),
                Convert.ToBase64String(alice.Fixture.Sign(Proofs.Tagged("kodosi-room-content-v1"u8,bytes))));
        }
        var first = Content(0);
        await store.Projects.PutContentAsync(project,task,alice.Approved,first,ct);
        await store.Projects.PutContentAsync(project,task,alice.Approved,first,ct);
        Assert.Equal(1,(await store.Db.ProjectItems.SingleAsync(ct)).Sequence);
        await store.Projects.PutContentAsync(project,task,alice.Approved,Content(1),ct);
        var stale = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(project,task,alice.Approved,first,ct));
        Assert.Equal(409,stale.Status);
        var wrongType = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(project,task,alice.Approved,Content(2,"message"),ct));
        Assert.Equal(409,wrongType.Status);
        var page = JsonSerializer.SerializeToElement(await store.Projects.ContentAsync(project,alice.User.Id,"task",0,null,1,ct),TestJson.Options);
        Assert.Equal(2,page.GetProperty("sequence").GetInt64());
        Assert.Single(page.GetProperty("items").EnumerateArray());
        Assert.False(page.GetProperty("hasMore").GetBoolean());
        var badSignature = first with { Signature=Convert.ToBase64String(new byte[IdentityWireFormat.MlDsa65SignatureLength]) };
        await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(project,task,alice.Approved,badSignature,ct));
    }

    [Fact]
    public async Task AMessageThatItsSenderSendsAgainIsToldAgain()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, alice, bob) = await TwoPersonProjectAsync(store, ct);
        var socket = new CapturingSocket();
        await using var events = new DeviceConnection(socket, bob.User.Id, bob.Device.Id, store.Connections.Relays, TimeProvider.System);
        store.Connections.Register(events);
        var message = Guid.CreateVersion7();
        var written = Item(project, message, "message", 0, alice);
        for (var time = 0; time < 2; time++)
        {
            await store.Projects.PutContentAsync(project, message, alice.Approved, written, ct);
            Assert.Equal(project, (await socket.ChangedAsync("projectContent")).GetProperty("projectId").GetGuid());
        }
    }

    [Fact]
    public async Task OnlyItsAuthorWritesTheNextVersionOfAMessageWhichKeepsItsPlaceInTheHistory()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, alice, bob) = await TwoPersonProjectAsync(store, ct);
        Guid first = Guid.CreateVersion7(), second = Guid.CreateVersion7(), third = Guid.CreateVersion7();
        await store.Projects.PutContentAsync(project, first, alice.Approved, Item(project, first, "message", 0, alice), ct);
        await store.Projects.PutContentAsync(project, second, bob.Approved, Item(project, second, "message", 0, bob), ct);
        await store.Projects.PutContentAsync(project, third, alice.Approved, Item(project, third, "message", 0, alice), ct);
        var other = await Assert.ThrowsAsync<ApiException>(() =>
            store.Projects.PutContentAsync(project, first, bob.Approved, Item(project, first, "message", 1, bob), ct));
        Assert.Equal(403, other.Status);
        await store.Projects.PutContentAsync(project, first, alice.Approved, Item(project, first, "message", 1, alice), ct);

        var changed = Assert.Single((await PageAsync(store, project, bob, 3, null, ct)).GetProperty("items").EnumerateArray());
        Assert.Equal((first, 2L, 4L, 1L), (changed.GetProperty("id").GetGuid(), changed.GetProperty("version").GetInt64(),
            changed.GetProperty("sequence").GetInt64(), changed.GetProperty("position").GetInt64()));
        Assert.Equal([first, second, third], Ids(await PageAsync(store, project, bob, 0, long.MaxValue, ct)));
        Assert.Equal([first], Ids(await PageAsync(store, project, bob, 0, 2, ct)));
    }

    [Fact]
    public async Task BlockingFiltersBeforePagingAndInvalidatesOnlyTheReadersHistory()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var project = Guid.CreateVersion7();
        var owner = await store.UserAsync("owner");
        var author = await store.UserAsync("author");
        var reader = await store.UserAsync("reader");
        await store.BefriendAsync(owner, reader);
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Shared"), ct);
        foreach (var member in new[] { author, reader })
            store.Db.ProjectMembers.Add(new ProjectMember { ProjectId = project, UserId = member.User.Id });
        await store.Db.SaveChangesAsync(ct);
        var hash = "";
        ProjectService.ProjectKeyWrite Keys(int version, int epoch, params TestUser[] people)
        {
            var body = KeyState(project, owner, owner, version, epoch, hash, people, people);
            hash = Convert.ToHexStringLower(SHA256.HashData(body));
            return Signed(owner, body);
        }
        await store.Projects.StoreKeysAsync(project, owner.Approved, Keys(1, 1, owner, reader, author), ct);
        var unrelated = Guid.CreateVersion7();
        await store.Projects.CreateAsync(reader.User.Id, new(unrelated, "Elsewhere"), ct);
        var kept = Guid.CreateVersion7();
        await store.Projects.PutContentAsync(project, kept, owner.Approved, Item(project, kept, "message", 0, owner), ct);
        for (var i = 0; i < 120; i++)
        {
            var post = Guid.CreateVersion7();
            await store.Projects.PutContentAsync(project, post, author.Approved, Item(project, post, "message", 0, author), ct);
        }
        var task = Guid.CreateVersion7();
        await store.Projects.PutContentAsync(project, task, author.Approved, Item(project, task, "task", 0, author), ct);
        Task Change(string action) => store.Friends.MutateAsync(reader.User.Id, author.User.Handle, action, ct);
        Task<JsonElement> History() => PageAsync(store, project, reader, 0, long.MaxValue, ct);
        Assert.Equal(100, Ids(await History()).Length);

        var socket = new CapturingSocket();
        await using var events = new DeviceConnection(socket, reader.User.Id, reader.Device.Id, store.Connections.Relays, TimeProvider.System);
        store.Connections.Register(events);
        await Change("block");
        var notice = await socket.ChangedAsync("projectContent");
        Assert.Equal(project, notice.GetProperty("projectId").GetGuid());
        Assert.False(notice.TryGetProperty("sequence", out var hint) && hint.ValueKind != JsonValueKind.Null);
        await Change("block");
        var filtered = await History();
        Assert.Equal([kept], Ids(filtered));
        Assert.False(filtered.GetProperty("hasMore").GetBoolean());
        Assert.Equal(1, filtered.GetProperty("blockRevision").GetInt64());
        Assert.Equal(122, filtered.GetProperty("blockChangedThrough").GetInt64());
        Assert.Equal([kept, task], Ids(await PageAsync(store, project, reader, 0, null, ct)));
        Assert.Equal(100, Ids(await PageAsync(store, project, owner, 0, long.MaxValue, ct)).Length);
        Assert.Equal(0, (await PageAsync(store, project, owner, 0, null, ct)).GetProperty("blockRevision").GetInt64());
        Assert.Equal(0, (await PageAsync(store, unrelated, reader, 0, null, ct)).GetProperty("blockRevision").GetInt64());

        var hidden = Guid.CreateVersion7();
        await store.Projects.PutContentAsync(project, hidden, author.Approved, Item(project, hidden, "message", 0, author), ct);
        var change = await PageAsync(store, project, reader, 122, null, ct);
        Assert.Empty(Ids(change));
        Assert.Equal(123, change.GetProperty("sequence").GetInt64());
        await store.Projects.ClearConversationAsync(project, reader.User.Id, 1, ct);
        await Change("unblock");
        await Change("unblock");
        var visible = await History();
        Assert.Equal(2, visible.GetProperty("blockRevision").GetInt64());
        Assert.Equal(123, visible.GetProperty("blockChangedThrough").GetInt64());
        Assert.Equal(1, visible.GetProperty("clearedPosition").GetInt64());
        Assert.Contains(hidden, Ids(visible));
        Assert.Empty(Ids(await PageAsync(store, project, reader, 0, 2, ct)));

        // A former author's posts remain subject to a block.
        await store.Projects.RemoveMemberAsync(project, owner.Approved, author.User.Id, ct, Keys(2, 2, owner, reader));
        await Change("block");
        var former = await History();
        Assert.Empty(Ids(former));
        Assert.Equal(3, former.GetProperty("blockRevision").GetInt64());

        // An offline reader can miss both the departure and an unblock outside the project.
        await store.Projects.RemoveMemberAsync(project, owner.Approved, reader.User.Id, ct, Keys(3, 3, owner));
        await store.RefusedAsync(404, () => History());
        await Change("unblock");
        store.Db.ChangeTracker.Clear();
        var invitation = Guid.CreateVersion7();
        await store.Projects.InviteAsync(project, owner.Approved, new(invitation, reader.User.Id, Keys(4, 3, owner, reader)), ct);
        await store.Projects.ResolveInvitationAsync(invitation, reader.Approved, true, ct);
        var back = await History();
        Assert.Equal(4, back.GetProperty("blockRevision").GetInt64());
        Assert.Equal(123, back.GetProperty("blockChangedThrough").GetInt64());
        Assert.Equal(0, back.GetProperty("clearedPosition").GetInt64());
        Assert.Contains(hidden, Ids(back));
    }

    [Fact]
    public async Task DeletingAnAuthorWhileBlockingThemKeepsBothChangesInOrder()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, reader, author) = await TwoPersonProjectAsync(store, ct);
        await store.BefriendAsync(reader, author);
        var post = Guid.CreateVersion7();
        await store.Projects.PutContentAsync(project, post, author.Approved, Item(project, post, "message", 0, author), ct);

        var pause = new PauseSave();
        await using var blocking = store.Fork(pause);
        await using var deletion = store.Fork();
        var block = blocking.Friends.MutateAsync(reader.User.Id, author.User.Handle, "block", ct);
        await pause.Reached.Task.WaitAsync(ct);
        var remove = deletion.Accounts.ForgetAsync(author.User.Issuer, author.User.Subject, DateTimeOffset.UtcNow, ct);
        try { await store.AssertWaitsForALockAsync(remove); }
        finally { pause.Resume.TrySetResult(); }
        await Task.WhenAll(block, remove);

        store.Db.ChangeTracker.Clear();
        var page = await PageAsync(store, project, reader, 0, null, ct);
        Assert.Empty(Ids(page));
        Assert.Equal(1, page.GetProperty("blockRevision").GetInt64());
        Assert.Equal(2, page.GetProperty("lastMessagePurgeSequence").GetInt64());
        Assert.False(await store.Db.Blocks.AnyAsync(ct));
    }

    [Fact]
    public async Task AClearHidesTheMessagesUpToItsPositionOnlyFromThePersonWhoClears()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, alice, bob) = await TwoPersonProjectAsync(store, ct);
        Guid first = Guid.CreateVersion7(), second = Guid.CreateVersion7(), third = Guid.CreateVersion7();
        await store.Projects.PutContentAsync(project, first, alice.Approved, Item(project, first, "message", 0, alice), ct);
        await store.Projects.PutContentAsync(project, second, bob.Approved, Item(project, second, "message", 0, bob), ct);
        var beyond = await Assert.ThrowsAsync<ApiException>(() => store.Projects.ClearConversationAsync(project, alice.User.Id, 3, ct));
        Assert.Equal(400, beyond.Status);
        await store.Projects.ClearConversationAsync(project, alice.User.Id, 2, ct);
        await store.Projects.PutContentAsync(project, third, bob.Approved, Item(project, third, "message", 0, bob), ct);
        await store.Projects.ClearConversationAsync(project, alice.User.Id, 1, ct);

        foreach (var (after, before) in new (long, long?)[] { (0, long.MaxValue), (0, null) })
        {
            var cleared = await PageAsync(store, project, alice, after, before, ct);
            Assert.Equal(2, cleared.GetProperty("clearedPosition").GetInt64());
            Assert.Equal([third], Ids(cleared));
            var kept = await PageAsync(store, project, bob, after, before, ct);
            Assert.Equal(0, kept.GetProperty("clearedPosition").GetInt64());
            Assert.Equal([first, second, third], Ids(kept));
        }
        var newest = JsonSerializer.SerializeToElement(await store.Projects.ContentAsync(project, alice.User.Id, "message", 0, long.MaxValue, 1, ct),
            TestJson.Options);
        Assert.False(newest.GetProperty("hasMore").GetBoolean());
    }

    [Fact]
    public async Task ASignedBodyThatNamesAFieldTwiceIsRefusedAsDevicesRefuseIt()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, alice, _) = await TwoPersonProjectAsync(store, ct);
        var message = Guid.CreateVersion7();
        var body = System.Text.Encoding.UTF8.GetBytes(System.Text.Encoding.UTF8.GetString(Convert.FromBase64String(Item(project, message, "message", 0, alice).Body))
            .Replace("\"kind\":\"message\"", "\"kind\":\"task\",\"kind\":\"message\"", StringComparison.Ordinal));
        var twice = new ProjectService.ContentWrite(0, alice.Device.Id, Convert.ToBase64String(body),
            Convert.ToBase64String(alice.Fixture.Sign(Proofs.Tagged("kodosi-room-content-v1"u8, body))));
        await Assert.ThrowsAsync<JsonException>(() => store.Projects.PutContentAsync(project, message, alice.Approved, twice, ct));
        Assert.False(await store.Db.ProjectItems.AnyAsync(ct));
    }

    private static async Task<(Guid Project, TestUser Alice, TestUser Bob)> TwoPersonProjectAsync(TestStore store, CancellationToken ct)
    {
        var alice = await store.UserAsync("alice"); var bob = await store.UserAsync("bob");
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(alice.User.Id, new(project, "Workspace"), ct);
        store.Db.ProjectMembers.Add(new ProjectMember { ProjectId = project, UserId = bob.User.Id });
        await store.Db.SaveChangesAsync(ct);
        await store.Projects.StoreKeysAsync(project, alice.Approved,
            Signed(alice, KeyState(project, alice, alice, 1, 1, "", [alice, bob], [alice, bob])), ct);
        return (project, alice, bob);
    }

    private static ProjectService.ContentWrite Item(Guid project, Guid id, string kind, long expected, TestUser author)
    {
        var bytes = JsonSerializer.SerializeToUtf8Bytes(new { roomId = project, id, kind, version = expected + 1,
            keyVersion = 1, epoch = 1, authorId = author.User.Id, deviceId = author.Device.Id,
            nonce = Convert.ToBase64String(new byte[12]), ciphertext = Convert.ToBase64String(new byte[20]) }, TestJson.Options);
        return new(expected, author.Device.Id, Convert.ToBase64String(bytes),
            Convert.ToBase64String(author.Fixture.Sign(Proofs.Tagged("kodosi-room-content-v1"u8, bytes))));
    }

    private static async Task<JsonElement> PageAsync(TestStore store, Guid project, TestUser reader, long after, long? before, CancellationToken ct) =>
        JsonSerializer.SerializeToElement(await store.Projects.ContentAsync(project, reader.User.Id, before is null ? null : "message", after, before, 100, ct),
            TestJson.Options);

    private static Guid[] Ids(JsonElement page) => [.. page.GetProperty("items").EnumerateArray().Select(x => x.GetProperty("id").GetGuid())];

    [Fact]
    public async Task AConcurrentSessionShareCannotRejoinAProjectAfterMemberRemoval()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice"); var bob = await store.UserAsync("bob");
        var project = Guid.CreateVersion7(); var session = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await store.Projects.CreateAsync(alice.User.Id,new(project,"Workspace"),ct);
        var history = await store.KeyProjectAsync(project);
        store.Db.ProjectMembers.Add(new ProjectMember { ProjectId=project,UserId=bob.User.Id });
        await store.Db.SaveChangesAsync(ct);
        await store.Sessions.CreateAsync(bob.User.Id,bob.Approved,new(session,incarnation,"Bob's session",bob.Device.Id,"Bob",null),ct);
        var pause = new PauseSave();
        await using var removal = store.Fork(pause); await using var attachment = store.Fork();
        var removing = removal.Projects.RemoveMemberAsync(project,alice.Approved,bob.User.Id,ct);
        await pause.Reached.Task.WaitAsync(TimeSpan.FromSeconds(5),ct);
        var attaching = attachment.Sessions.AttachAsync(session, bob.User.Id, bob.Approved,
            new(incarnation, 1, project, bob.ProjectChoice(session, incarnation, project, 1, history)), ct);
        try {
            await store.AssertWaitsForALockAsync(attaching);
        } finally { pause.Resume.TrySetResult(); }
        await removing;
        await Assert.ThrowsAsync<ApiException>(async () => await attaching);
        store.Db.ChangeTracker.Clear();
        Assert.Null((await store.Db.Sessions.SingleAsync(ct)).ProjectId);
        Assert.Single(await store.Sessions.ListAsync(bob.User.Id, bob.Device.Id, ct));
    }

    private sealed class PauseSave : SaveChangesInterceptor
    {
        public TaskCompletionSource Reached { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public TaskCompletionSource Resume { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public override async ValueTask<InterceptionResult<int>> SavingChangesAsync(DbContextEventData data, InterceptionResult<int> result, CancellationToken ct=default)
        { Reached.TrySetResult(); await Resume.Task.WaitAsync(ct); return result; }
    }

    [Fact]
    public async Task ProjectRecipientKeysOfAnAbsentMemberStayAvailableWhileTheIdentityIsRefused()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice"); var bob = await store.UserAsync("bob"); var carol = await store.UserAsync("carol");
        var (first, second) = Kodosi.Friends.FriendService.Pair(alice.User.Id, bob.User.Id);
        store.Db.Friendships.Add(new Friendship { FirstUserId = first, SecondUserId = second, RequestedBy = alice.User.Id, Accepted = true, CreatedAt = DateTimeOffset.UtcNow });
        await store.Db.SaveChangesAsync(ct);
        var key = new byte[ProjectService.ProjectPublicKeyLength];
        await store.Projects.RegisterProjectKeyAsync(bob.Approved,
            new(Convert.ToBase64String(key), Convert.ToBase64String(bob.Fixture.Sign(Proofs.ProjectRecipient(bob.User.Id, bob.Device.Id, key)))), ct);
        var list = await store.Db.DeviceLists.SingleAsync(x => x.UserId == bob.User.Id, ct);
        list.ExpiresAtMs = DateTimeOffset.UtcNow.AddMinutes(-1).ToUnixTimeMilliseconds();
        await store.Db.SaveChangesAsync(ct);
        var refused = await Assert.ThrowsAsync<ApiException>(() => store.Devices.IdentityAsync(alice.User.Id, bob.User.Id, null, ct));
        Assert.Equal(400, refused.Status);
        var keys = JsonSerializer.SerializeToElement(await store.Projects.RecipientKeysAsync(alice.User.Id, bob.User.Id, ct), TestJson.Options);
        Assert.Equal(bob.Device.Id, Assert.Single(keys.EnumerateArray()).GetProperty("deviceId").GetString());
        var stranger = await Assert.ThrowsAsync<ApiException>(() => store.Projects.RecipientKeysAsync(carol.User.Id, bob.User.Id, ct));
        Assert.Equal(404, stranger.Status);
    }

    [Fact]
    public async Task TheKeyHistoryComesInPagesOfABoundedSize()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice");
        var project = new Project { Id = Guid.CreateVersion7(), OwnerUserId = alice.User.Id, Name = "Workspace", KeyVersion = 10 };
        store.Db.Projects.Add(project);
        for (var version = 1; version <= 10; version++)
            store.Db.ProjectKeyStates.Add(new ProjectKeyState { ProjectId = project.Id, Version = version, Epoch = 1, Body = new byte[700_000],
                Signature = new byte[IdentityWireFormat.MlDsa65SignatureLength] });
        await store.Db.SaveChangesAsync(ct);
        async Task<long[]> PageAsync(long after)
        {
            var page = JsonSerializer.SerializeToElement(await store.Projects.KeyHistoryAsync(project.Id, alice.User.Id, after, ct), TestJson.Options);
            Assert.Equal(10, page.GetProperty("version").GetInt64());
            return page.GetProperty("states").EnumerateArray().Select(x => x.GetProperty("version").GetInt64()).ToArray();
        }
        Assert.Equal(new long[] { 1, 2, 3, 4, 5 }, await PageAsync(0));
        Assert.Equal(new long[] { 6, 7, 8, 9, 10 }, await PageAsync(5));
        Assert.Empty(await PageAsync(10));
        var stranger = await store.UserAsync("stranger");
        await Assert.ThrowsAsync<ApiException>(() => store.Projects.KeyHistoryAsync(project.Id, stranger.User.Id, 0, ct));
    }

    [Fact]
    public async Task ADeviceKeepsTheProjectKeyItRegisteredFirst()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var bob = await store.UserAsync("bob");
        ProjectService.RecipientKeyWrite Key(byte fill)
        {
            var key = Enumerable.Repeat(fill, ProjectService.ProjectPublicKeyLength).ToArray();
            return new(Convert.ToBase64String(key), Convert.ToBase64String(bob.Fixture.Sign(Proofs.ProjectRecipient(bob.User.Id, bob.Device.Id, key))));
        }
        await store.Projects.RegisterProjectKeyAsync(bob.Approved, Key(1), ct);
        await store.Projects.RegisterProjectKeyAsync(bob.Approved, Key(1), ct);
        var changed = await Assert.ThrowsAsync<ApiException>(() => store.Projects.RegisterProjectKeyAsync(bob.Approved, Key(2), ct));
        Assert.Equal(409, changed.Status);
        Assert.Equal(1, (await store.Db.ProjectRecipientKeys.SingleAsync(x => x.DeviceId == bob.Device.Id, ct)).PublicKey[0]);
    }

    [Fact]
    public async Task TheNextKeysOfAProjectKeepAMemberWhoseAccountWasDeletedButNoOtherPerson()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var bob = await store.UserAsync("bob"); var carol = await store.UserAsync("carol");
        var dave = await store.UserAsync("dave");
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Workspace"), ct);
        store.Db.ProjectMembers.AddRange(new ProjectMember { ProjectId = project, UserId = bob.User.Id }, new ProjectMember { ProjectId = project, UserId = carol.User.Id });
        await store.Db.SaveChangesAsync(ct);
        TestUser[] members = [owner, bob, carol];
        async Task<string> StoreAsync(TestUser author, long version, long epoch, string previous, TestUser[] named, TestUser[] recipients)
        {
            var state = KeyState(project, owner, author, version, epoch, previous, named, recipients);
            await store.Projects.StoreKeysAsync(project, author.Approved, Signed(author, state), ct);
            return Convert.ToHexStringLower(SHA256.HashData(state));
        }
        var history = await StoreAsync(owner, 1, 1, "", members, [owner, bob, carol]);
        await store.Accounts.DeleteSignedInAsync(carol.User, DateTimeOffset.UtcNow, ct);

        history = await StoreAsync(owner, 2, 2, history, members, [owner, bob]);
        foreach (var other in new[] { dave, await store.UserAsync("removed") })
        {
            if (other != dave) await store.Accounts.DeleteSignedInAsync(other.User, DateTimeOffset.UtcNow, ct);
            var refused = await Assert.ThrowsAsync<ApiException>(() => StoreAsync(owner, 3, 2, history, [.. members, other], [owner, bob]));
            Assert.Equal(409, refused.Status);
        }
        await StoreAsync(bob, 3, 2, history, members, [owner, bob]);
    }

    [Fact]
    public async Task TheServerStoresOnlyAKeyStateThatContinuesTheHistoryAndThatItsAuthorMayWrite()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var bob = await store.UserAsync("bob"); var carol = await store.UserAsync("carol");
        var dave = await store.UserAsync("dave");
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Workspace"), ct);
        store.Db.ProjectMembers.AddRange(new ProjectMember { ProjectId = project, UserId = bob.User.Id }, new ProjectMember { ProjectId = project, UserId = carol.User.Id });
        await store.Db.SaveChangesAsync(ct);
        TestUser[] all = [owner, bob, carol];
        static string Hash(byte[] state) => Convert.ToHexStringLower(SHA256.HashData(state));
        async Task RefusedAsync(int status, string rule, TestUser caller, ProjectService.ProjectKeyWrite write)
        {
            var before = await store.Db.ProjectKeyStates.CountAsync(ct);
            await store.RefusedAsync(status, () => store.Projects.StoreKeysAsync(project, caller.Approved, write, ct), rule);
            Assert.Equal(before, await store.Db.ProjectKeyStates.CountAsync(ct));
        }

        await RefusedAsync(400, "a member writes the first keys", bob, Signed(bob, KeyState(project, owner, bob, 1, 1, "", all, all)));
        await RefusedAsync(400, "the first keys start at a later epoch", owner, Signed(owner, KeyState(project, owner, owner, 1, 2, "", all, all)));
        await RefusedAsync(400, "the first keys name a history", owner, Signed(owner, KeyState(project, owner, owner, 1, 1, Hash([1]), all, all)));
        var first = KeyState(project, owner, owner, 1, 1, "", all, all);
        await store.Projects.StoreKeysAsync(project, owner.Approved, Signed(owner, first), ct);

        var next = KeyState(project, owner, owner, 2, 1, Hash(first), all, all);
        await RefusedAsync(403, "another key signed the state", owner,
            new(owner.Device.Id, Convert.ToBase64String(next), Signed(bob, next).Signature));
        var asTheOwner = KeyState(project, owner, owner, 2, 1, Hash(first), all, all, device: bob.Device.Id);
        await RefusedAsync(409, "a member sends a state that names the owner as its author", bob,
            new(bob.Device.Id, Convert.ToBase64String(asTheOwner), Signed(bob, asTheOwner).Signature));
        await RefusedAsync(409, "the state names another device than the one that signed", owner,
            Signed(owner, KeyState(project, owner, owner, 2, 1, Hash(first), all, all, device: "another device")));
        await RefusedAsync(400, "the state has no recipient", owner, Signed(owner, KeyState(project, owner, owner, 2, 1, Hash(first), all, [])));
        await RefusedAsync(409, "the state is of another project", owner,
            Signed(owner, KeyState(Guid.CreateVersion7(), owner, owner, 2, 1, Hash(first), all, all)));
        await RefusedAsync(409, "the state names another owner", owner, Signed(owner, KeyState(project, bob, owner, 2, 1, Hash(first), all, all)));
        await RefusedAsync(409, "the state skips a version", owner, Signed(owner, KeyState(project, owner, owner, 3, 1, Hash(first), all, all)));
        await RefusedAsync(409, "the state continues another history", owner, Signed(owner, KeyState(project, owner, owner, 2, 1, Hash([1]), all, all)));
        await RefusedAsync(409, "the epoch jumps", owner, Signed(owner, KeyState(project, owner, owner, 2, 3, Hash(first), all, all)));
        await RefusedAsync(400, "a recipient is no member", owner, Signed(owner, KeyState(project, owner, owner, 2, 1, Hash(first), all, [owner, dave])));

        store.Db.ProjectInvitations.Add(new ProjectInvitation { Id = Guid.CreateVersion7(), ProjectId = project, UserId = dave.User.Id, InviterUserId = owner.User.Id });
        await store.Db.SaveChangesAsync(ct);
        TestUser[] withDave = [.. all, dave];
        await RefusedAsync(403, "a member adds a person", bob, Signed(bob, KeyState(project, owner, bob, 2, 1, Hash(first), withDave, withDave)));
        await RefusedAsync(400, "the rotation loses its history", owner,
            Signed(owner, KeyState(project, owner, owner, 2, 2, Hash(first), withDave, withDave, link: false)));
        await RefusedAsync(400, "the state predates its signing identity", owner,
            Signed(owner, KeyState(project, owner, owner, 2, 1, Hash(first), withDave, withDave, created: 0)));
        var outdated = dave with { List = owner.List };
        await RefusedAsync(409, "a member has a different published identity", owner,
            Signed(owner, KeyState(project, owner, owner, 2, 1, Hash(first), [.. all, outdated], all)));
        var second = KeyState(project, owner, owner, 2, 1, Hash(first), withDave, withDave);
        await store.Projects.StoreKeysAsync(project, owner.Approved, Signed(owner, second), ct);

        await store.Db.ProjectMembers.Where(x => x.ProjectId == project && x.UserId == carol.User.Id).ExecuteDeleteAsync(ct);
        TestUser[] left = [owner, bob, dave];
        await RefusedAsync(403, "a member removes another person", bob, Signed(bob, KeyState(project, owner, bob, 3, 2, Hash(second), left, left)));
        await RefusedAsync(400, "a person leaves and the keys stay", owner, Signed(owner, KeyState(project, owner, owner, 3, 1, Hash(second), left, left)));
        var third = KeyState(project, owner, owner, 3, 2, Hash(second), left, left);
        await store.Projects.StoreKeysAsync(project, owner.Approved, Signed(owner, third), ct);
        await RefusedAsync(409, "the epoch goes back", owner, Signed(owner, KeyState(project, owner, owner, 4, 1, Hash(third), left, left)));
    }

    [Fact]
    public async Task APersonCanLeaveAfterTheDeviceListThatTheProjectKnowsRanOut()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var bob = await store.UserAsync("bob");
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        bob.List.Body = DeviceFixture.ListBody(bob.User.Id, 1, [(bob.Device.Id, bob.Device.Id)], bob.Device.Id, bob.List.IssuedAtMs, now - 10_000);
        bob.List.Signature = bob.Fixture.Sign(Proofs.Tagged(DomainTags.DeviceListV1, bob.List.Body));
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Workspace"), ct);
        store.Db.ProjectMembers.Add(new ProjectMember { ProjectId = project, UserId = bob.User.Id });
        await store.Db.SaveChangesAsync(ct);
        TestUser[] both = [owner, bob];
        var first = KeyState(project, owner, owner, 1, 1, "", both, both, created: now - 30_000);
        await store.Projects.StoreKeysAsync(project, owner.Approved, Signed(owner, first), ct);

        var history = Convert.ToHexStringLower(SHA256.HashData(first));
        await store.RefusedAsync(400, () => store.Projects.StoreKeysAsync(project, bob.Approved,
            Signed(bob, KeyState(project, owner, bob, 2, 1, history, both, both)), ct), "a member who stays signs with an old list");
        await store.Projects.RemoveMemberAsync(project, bob.Approved, bob.User.Id, ct,
            Signed(bob, KeyState(project, owner, bob, 2, 2, history, [owner], [owner])));
        Assert.Equal(2, await store.Db.ProjectKeyStates.CountAsync(x => x.ProjectId == project, ct));
    }

    [Fact]
    public async Task TheServerStoresOnlyContentThatItsAuthorSignedForTheCurrentKeysOfTheProject()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, alice, bob) = await TwoPersonProjectAsync(store, ct);
        var id = Guid.CreateVersion7();
        ProjectService.ContentWrite Write(TestUser signer, string kind = "message", Guid? room = null, Guid? item = null, Guid? author = null,
            string? device = null, long version = 1, long keyVersion = 1, long epoch = 1, int nonce = 12, int ciphertext = 20)
        {
            var bytes = JsonSerializer.SerializeToUtf8Bytes(new { roomId = room ?? project, id = item ?? id, kind, version, keyVersion, epoch,
                authorId = author ?? alice.User.Id, deviceId = device ?? alice.Device.Id,
                nonce = Convert.ToBase64String(new byte[nonce]), ciphertext = Convert.ToBase64String(new byte[ciphertext]) }, TestJson.Options);
            return new(0, alice.Device.Id, Convert.ToBase64String(bytes),
                Convert.ToBase64String(signer.Fixture.Sign(Proofs.Tagged("kodosi-room-content-v1"u8, bytes))));
        }
        foreach (var (status, rule, write) in new (int, string, ProjectService.ContentWrite)[]
        {
            (403, "another key signed the content", Write(bob)),
            (400, "the kind is unknown", Write(alice, kind: "note")),
            (400, "the content is of another project", Write(alice, room: Guid.CreateVersion7())),
            (400, "the content has another id than its place", Write(alice, item: Guid.CreateVersion7())),
            (400, "the content names another author", Write(alice, author: bob.User.Id)),
            (400, "the content names another device", Write(alice, device: bob.Device.Id)),
            (400, "the version is not the next one", Write(alice, version: 2)),
            (400, "the nonce is short", Write(alice, nonce: 8)),
            (400, "the ciphertext is shorter than its tag", Write(alice, ciphertext: 8)),
            (409, "the content is for other keys", Write(alice, keyVersion: 2)),
            (400, "the content is for another epoch", Write(alice, epoch: 2)),
        })
        {
            var refused = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(project, id, alice.Approved, write, ct));
            Assert.True(status == refused.Status, $"{rule}: {refused.Status} {refused.Message}");
            store.Db.ChangeTracker.Clear();
        }
        Assert.False(await store.Db.ProjectItems.AnyAsync(ct));
        await store.Projects.PutContentAsync(project, id, alice.Approved, Write(alice), ct);
        Assert.Equal(id, (await store.Db.ProjectItems.SingleAsync(ct)).Id);
    }

    internal static ProjectService.ProjectKeyWrite InitialKeys(Guid project, TestUser owner) =>
        Signed(owner, KeyState(project, owner, owner, 1, 1, "", [owner], [owner]));

    private static object SealedKey => new { nonce = Convert.ToBase64String(new byte[12]), ciphertext = Convert.ToBase64String(new byte[48]) };

    internal static object Recipient(Guid userId, string deviceId) =>
        new { userId, deviceId, kemCiphertext = Convert.ToBase64String(new byte[1120]), @sealed = SealedKey };

    private static byte[] KeyState(Guid project, TestUser owner, TestUser author, long version, long epoch, string previousHash,
        TestUser[] members, TestUser[] recipients, string? device = null, long? created = null, bool link = true) => JsonSerializer.SerializeToUtf8Bytes(new
    {
        roomId = project, ownerUserId = owner.User.Id, authorId = author.User.Id, deviceId = device ?? author.Device.Id,
        version, epoch, createdAtMs = created ?? DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(), previousHash,
        members = members.ToDictionary(x => x.User.Id, x => x.Identity),
        recipients = recipients.Select(x => Recipient(x.User.Id, x.Device.Id)),
        previousKey = epoch > 1 && link ? SealedKey : null
    }, TestJson.Options);

    private static ProjectService.ProjectKeyWrite Signed(TestUser author, byte[] state) =>
        new(author.Device.Id, Convert.ToBase64String(state), Convert.ToBase64String(author.Fixture.Sign(Proofs.Tagged("kodosi-room-state-v1"u8, state))));
}
