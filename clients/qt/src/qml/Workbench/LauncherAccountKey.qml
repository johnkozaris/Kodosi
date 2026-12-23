pragma ComponentBehavior: Bound
pragma Translator: "AgentLauncher"

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

/// The account that the agent works with, and a way to another one.
PickerKey {
    id: root

    required property AgentChoice choice
    readonly property var launcher: choice.launcher
    readonly property var info: choice.info
    readonly property var account: choice.account
    property bool adding: false

    function rows(): var {
        const rows = (info?.accounts ?? []).map((entry, place) => {
            const title = launcher.accountTitle(entry.name, info.program)
            return { id: entry.name, kind: "choice", title: title, subtitle: entry.identity || qsTr("Signs in when it starts"),
                icon: "account", initial: title.charAt(0), key: entry.folder || entry.command, signedIn: !!entry.identity,
                tint: Identity.accountTint(choice.agent, place), usage: choice.usageOf(entry), loadsUsage: choice.loadsUsage(entry),
                current: entry.name === account?.name }
        })
        if (info?.addsAccounts)
            rows.push({ id: "menu.add", kind: "action", title: qsTr("Add an account"),
                subtitle: qsTr("Another subscription with its own sign-in"), icon: "slot", glyph: "add" })
        return rows
    }

    visible: choice.installed && (info.accounts.length > 1 || info.addsAccounts === true)
    title: choice.accountTitle
    Accessible.name: qsTr("Account")
    tip: open ? "" : [account?.identity, choice.usage?.spoken].filter(part => !!part).join("\n")
    glyph: AccountMark {
        size: root.choice.usage || loading ? 20 : 16
        initial: root.title.charAt(0)
        key: root.choice.accountKey
        signedIn: !!root.account?.identity
        usage: root.choice.usage
        loading: root.info !== null && root.choice.loadsUsage(root.account)
        tint: root.choice.accountTint
        look: root.look

        Behavior on size { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
    }
    menu: LauncherDropdown {
        id: dropdown

        parent: root
        onAboutToShow: {
            root.adding = false
            root.launcher.refreshUsage()
        }
        onOpened: list.reset()

        contentItem: Item {
            implicitWidth: root.adding ? 340 : list.implicitWidth
            implicitHeight: root.adding ? newAccount.implicitHeight + 28 : list.implicitHeight

            PickerList {
                id: list

                visible: !root.adding
                width: parent.width
                rows: root.rows()
                listWidth: 330
                onPicked: id => {
                    if (id === "menu.add") {
                        root.adding = true
                        name.text = ""
                        name.forceActiveFocus()
                    } else {
                        root.choice.pick("account", id)
                        dropdown.close()
                    }
                }
                onClosed: dropdown.close()
            }
            ColumnLayout {
                id: newAccount

                readonly property string slug: name.text.trim().toLowerCase().split(/\s+/).filter(part => part.length > 0).join("-")
                readonly property string folder: (root.info?.accounts[0]?.folder || "~/." + (root.info?.program ?? "")) + "-" + slug

                function submit(): void {
                    if (slug.length > 0 && !root.launcher.addingAccount)
                        root.launcher.addAccount(root.choice.agent, name.text)
                }

                visible: root.adding
                x: 14
                y: 14
                width: parent.width - 28
                spacing: 8

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10

                    AccountMark {
                        initial: newAccount.slug.charAt(0) || "+"
                        key: newAccount.folder
                        size: 30
                    }
                    KTextField {
                        id: name

                        Layout.fillWidth: true
                        placeholderText: qsTr("work, personal…")
                        Accessible.name: qsTr("Account name")
                        Keys.onEscapePressed: dropdown.close()
                        onAccepted: newAccount.submit()
                    }
                    KButton {
                        variant: KButton.Primary
                        text: qsTr("Add")
                        working: root.launcher.addingAccount
                        enabled: newAccount.slug.length > 0 && !root.launcher.addingAccount
                        onClicked: newAccount.submit()
                    }
                }
                Footnote {
                    Layout.fillWidth: true
                    Layout.leftMargin: 40
                    text: newAccount.slug.length === 0 ? qsTr("%1 asks you to sign in the first time.").arg(root.choice.label) : newAccount.folder
                    color: KodosiTheme.inkFaint
                    font.family: newAccount.slug.length === 0 ? Application.font.family : "monospace"
                    elide: Text.ElideMiddle
                }
                Footnote {
                    Layout.leftMargin: 40
                    visible: text.length > 0
                    text: root.launcher.accountError
                    color: KodosiTheme.caution
                    wraps: true
                }
            }
        }
    }

    Connections {
        target: root.launcher

        function onAccountAdded() {
            dropdown.close()
        }
    }
}
