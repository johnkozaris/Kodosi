use super::Command;
use serde_json::{Value, json};

const ID: &str = "11111111-1111-4111-8111-111111111111";
#[cfg(unix)]
const DIRECTORY: &str = "/tmp/project";
#[cfg(windows)]
const DIRECTORY: &str = r"C:\project";

pub(crate) fn envelope(mut value: Value) -> Value {
    value["accountUserId"] = Value::Null;
    value["accountEpoch"] = json!(0);
    value
}

#[test]
fn browser_copy_requires_an_explicit_scope() {
    let mut copy = json!({"type": "browser.copy", "requestId": ID, "name": "Firefox"});
    assert!(serde_json::from_value::<Command>(copy.clone()).is_err());
    for bad in [
        Value::Null,
        json!(""),
        json!({"site":null}),
        json!({"sites":"all"}),
    ] {
        copy["scope"] = bad;
        assert!(serde_json::from_value::<Command>(copy.clone()).is_err());
    }
    for scope in [json!({"site":"example.com"}), json!("all")] {
        copy["scope"] = scope;
        let command: Command = serde_json::from_value(copy.clone()).unwrap();
        assert_eq!(serde_json::to_value(command).unwrap(), copy);
    }
}

pub(crate) fn commands() -> Vec<Value> {
    let mut values = [
        "auth.login.start",
        "auth.login.cancel",
        "auth.logout",
        "auth.deleteAccount",
        "auth.deleteAccount.cancel",
        "auth.refresh",
        "devices.refresh",
        "connection.retry",
        "devices.reset",
        "devices.recovery.create",
        "devices.link.startSelf",
        "devices.link.cancelSelf",
        "devices.link.offer",
        "devices.link.offer.cancel",
        "friends.refresh",
        "friends.invite",
        "session.list",
        "session.restore",
        "session.details",
        "project.list",
        "push.unregister",
    ]
    .into_iter()
    .map(|kind| json!({"type":kind,"requestId":ID}))
    .collect::<Vec<_>>();
    values.extend([
        json!({"type":"auth.login.start","requestId":ID,"browser":"system"}),
        json!({"type":"auth.login.start","requestId":ID,"browser":"app"}),
        json!({"type":"auth.login.finish","requestId":ID,"url":"com.kodosi:/auth?code=c&state=s"}),
        json!({"type":"devices.revoke","requestId":ID,"deviceId":"native-device-name"}),
        json!({"type":"devices.reset.cancel","requestId":ID,"resetId":ID}),
        json!({"type":"devices.link.check","requestId":ID,"code":"ABCD-EFGH-JKMN"}),
        json!({"type":"devices.link.approve","requestId":ID,"code":"ABCD-EFGH-JKMN"}),
        json!({"type":"devices.link.startSelf","requestId":ID,"code":format!("kodosi://device/join/{ID}#{}", "A".repeat(43))}),
        json!({"type":"devices.recovery.use","requestId":ID,"key":"ABCD-EFGH-JKMN-PQRS-TVWX-YZ01-2345-6789"}),
        json!({"type":"push.register","requestId":ID,"platform":"apns","token":"0f".repeat(32),"environment":"production"}),
        json!({"type":"push.register","requestId":ID,"platform":"fcm","token":"fcm:token-1"}),
        json!({"type":"friends.befriend","username":"example","requestId":ID}),
        json!({"type":"friends.block","username":"example","requestId":ID}),
        json!({"type":"friends.unblock","username":"example","requestId":ID}),
        json!({"type":"friends.report","username":"example","note":"Sent spam\nto all of us","requestId":ID}),
        json!({"type":"session.create","requestId":ID,"name":"Terminal"}),
        json!({"type":"session.create","requestId":ID,"name":"Resume","workingDir":DIRECTORY,"resume":{"provider":"claude","nativeConversationId":ID}}),
        json!({"type":"session.rename","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"name":"Renamed"}),
        json!({"type":"session.openRemote","requestId":ID,"sessionId":ID}),
        json!({"type":"session.disconnect","requestId":ID,"sessionId":ID}),
        json!({"type":"session.visible","requestId":ID,"sessionIds":[ID],"watching":true,"onScreen":true}),
        json!({"type":"app.presence","requestId":ID,"state":"here"}),
        json!({"type":"app.lifecycle","requestId":ID,"state":"background"}),
        json!({"type":"app.network","requestId":ID}),
        json!({"type":"app.resync","requestId":ID}),
        json!({"type":"app.look","requestId":ID,"look":"light"}),
        json!({"type":"screen.status","requestId":ID}),
        json!({"type":"screen.allow","requestId":ID,"allowed":true}),
        json!({"type":"session.share","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"userIds":[ID]}),
        json!({"type":"session.share","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"userIds":[ID],"expectedUserIds":[]}),
        json!({"type":"session.attachProject","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"projectId":null,"expectedProjectId":null,"expectedUserIds":[]}),
        json!({"type":"sharing.answer","requestId":ID,"approvalId":ID,"allow":true}),
        json!({"type":"session.hide","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID}),
        json!({"type":"session.face","requestId":ID,"sessionId":ID,"face":"chat"}),
        json!({"type":"session.arrange","requestId":ID,"sessionIds":[ID]}),
        json!({"type":"session.unread","requestId":ID,"sessionId":ID,"unread":true}),
        json!({"type":"project.create","requestId":ID,"name":"Release"}),
        json!({"type":"project.unread","requestId":ID,"projectId":ID,"unread":false}),
        json!({"type":"project.rename","requestId":ID,"projectId":ID,"name":"Renamed"}),
        json!({"type":"provider.discoverConversations","requestId":ID,"provider":"claude","workingDirectory":DIRECTORY}),
        json!({"type":"provider.readConversation","requestId":ID,"provider":"copilot","workingDirectory":DIRECTORY,"nativeConversationId":ID,"beforeByte":123,"limit":2,"maxBytes":4096}),
        json!({"type":"provider.inspect","requestId":ID,"provider":"claude"}),
        json!({"type":"folders.list","requestId":ID,"path":DIRECTORY}),
        json!({"type":"power.sleep","requestId":ID}),
        json!({"type":"power.keepAwake","requestId":ID,"keepAwake":"always"}),
        json!({"type":"power.wake","requestId":ID,"deviceId":ID}),
        json!({"type":"power.test","requestId":ID,"deviceId":ID}),
        json!({"type":"power.describe","requestId":ID}),
        json!({"type":"power.signal","requestId":ID,"sleeper":{"system":"linux","links":[{"hardware":"02:00:5e:10:20:30","medium":"cable","address":"192.168.1.20","prefix":24,"router":"02:00:5e:00:00:01","wakes":"on"}],"public":"203.0.113.7","fastStartup":false}}),
        json!({"type":"power.tested","requestId":ID,"hardware":"02:00:5e:10:20:30","woke":true}),
        resize(),
        json!({"type":"project.show","requestId":ID,"projectId":ID}),
        json!({"type":"dosi.send","requestId":ID,"text":"What needs me?\nAnd why?","context":{"terminal":ID,"project":null}}),
        json!({"type":"dosi.stop","requestId":ID}),
        json!({"type":"dosi.unqueue","requestId":ID,"queuedId":ID}),
        json!({"type":"dosi.answer","requestId":ID,"itemId":ID,"choices":["work"]}),
        json!({"type":"dosi.ask","requestId":ID,"token":ID,"question":"Overwrite the notes?","options":["Yes","No"],"keys":["y","n"],"multiple":false,"terminal":ID}),
        json!({"type":"dosi.new","requestId":ID}),
        json!({"type":"dosi.setup","requestId":ID,"change":{"type":"pick","agent":"claude","account":"default","model":"opus","effort":"high"}}),
        json!({"type":"dosi.setup","requestId":ID,"change":{"type":"tab","agent":"codex"}}),
        json!({"type":"dosi.file.read","requestId":ID,"file":"memory"}),
        json!({"type":"dosi.file.write","requestId":ID,"file":"instructions","expectedRevision":"0".repeat(64),"text":"# Dosi\n\nBe brief."}),
        json!({"type":"dosi.history","requestId":ID,"before":ID}),
        json!({"type":"meeting.control","requestId":ID,"target":{"sessionId":ID,"incarnationId":ID,"agent":"codex"},"action":{"kind":"start","source":"Zoom","notes":true,"everyoneKnows":true}}),
        json!({"type":"meeting.reply","requestId":ID,"ticket":ID,"report":{"state":"preparing"}}),
        json!({"type":"meeting.start","requestId":ID,"source":"Zoom","utcOffsetMinutes":120,"notes":true,"room":false}),
        json!({"type":"meeting.heard","requestId":ID,"call":ID,"side":"others","words":[{"text":" Hello.","start":0,"end":400,"speaker":0}],"until":400}),
        json!({"type":"meeting.stop","requestId":ID,"call":ID}),
        json!({"type":"session.focus","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"clientId":ID,"subscriptionGeneration":1}),
        json!({"type":"session.blur","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"clientId":ID,"subscriptionGeneration":1}),
        json!({"type":"chat.send","requestId":ID,"pipe":ID,"destination":ID,"messageId":ID,"text":"What is on it?","pictures":[DIRECTORY]}),
    ]);
    values.extend(
        [
            "friends.request.accept",
            "friends.request.reject",
            "friends.request.cancel",
            "friends.remove",
            "friends.identity.trust",
        ]
        .into_iter()
        .map(|kind| json!({"type":kind,"requestId":ID,"username":"example"})),
    );
    let invite = format!("kodosi:example:{}", "ab".repeat(32));
    values.extend([
        json!({"type":"friends.befriend","username":invite,"requestId":ID}),
        json!({"type":"friends.verify","requestId":ID,"username":"example","invite":invite}),
    ]);
    values.extend(["session.close","session.interrupt","session.leave"].into_iter().map(|kind| json!({"type":kind,"requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID})));
    values.extend(
        ["project.delete", "project.open", "project.leave"]
            .into_iter()
            .map(|kind| json!({"type":kind,"requestId":ID,"projectId":ID})),
    );
    values.extend(
        ["project.invite", "project.removeMember"]
            .into_iter()
            .map(|kind| json!({"type":kind,"requestId":ID,"projectId":ID,"userId":ID})),
    );
    values.extend(
        ["project.invitation.accept", "project.invitation.reject"]
            .into_iter()
            .map(|kind| json!({"type":kind,"requestId":ID,"invitationId":ID})),
    );
    values
}

fn resize() -> Value {
    json!({"type":"session.resize","sessionId":ID,"requestId":ID,"expectedRuntimeIncarnationId":ID,"subscriptionId":ID,"subscriptionGeneration":1,"surfaceGeneration":1,"cols":80,"rows":24,"widthPixels":800,"heightPixels":480,"cellWidthPixels":10,"cellHeightPixels":20})
}
