#pragma once
#include "accessibility/AccessibilityScope.hpp"
#include "app/ApplicationLifecycleModel.hpp"
#include "canvas/BrowserVideo.hpp"
#include "canvas/CanvasWeb.hpp"
#include "canvas/ScreenVideo.hpp"
#include "platform/DesktopFileIntegration.hpp"
#include "platform/DesktopTray.hpp"
#include "presentation/account/AccountModel.hpp"
#include "presentation/account/DevicesModel.hpp"
#include "presentation/agents/Agents.hpp"
#include "presentation/agents/AgentsLook.hpp"
#include "presentation/AppWindows.hpp"
#include "presentation/Pipes.hpp"
#include "presentation/canvas/CanvasFiles.hpp"
#include "presentation/canvas/CanvasModel.hpp"
#include "presentation/chat/ChatProse.hpp"
#include "presentation/chat/SessionChats.hpp"
#include "presentation/dosi/DosiModel.hpp"
#include "presentation/KeyedListModel.hpp"
#include "presentation/launcher/AgentLauncherModel.hpp"
#include "presentation/Link.hpp"
#include "presentation/notes/Notes.hpp"
#include "presentation/people/PeopleModel.hpp"
#include "presentation/people/SharingModel.hpp"
#include "presentation/projects/ProjectsModel.hpp"
#include "presentation/providers/ConversationHistoryModel.hpp"
#include "presentation/providers/ProviderFilesModel.hpp"
#include "presentation/sessions/SessionActionsModel.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"
#include "presentation/sessions/SessionOpener.hpp"
#include "presentation/sessions/SessionTilingLayoutModel.hpp"
#include "presentation/sessions/StageModel.hpp"
#include "presentation/settings/AppearanceModel.hpp"
#include "presentation/settings/BrowserSettingsModel.hpp"
#include "presentation/settings/DesktopSettings.hpp"
#include "presentation/settings/ScreenSharingModel.hpp"
#include "presentation/settings/ShortcutsModel.hpp"
#include "presentation/WorkbenchModel.hpp"
#include "presentation/Workspace.hpp"
#include "terminal/TerminalSurfaceController.hpp"
#include "terminal/TerminalView.hpp"
#include <QQmlEngine>
#include <QtQml/qqmlregistration.h>
namespace kodosi::qml {
/// Declares a model that the app provides as the QML singleton of that name. moc needs its full name.
#define KODOSI_PROVIDED(Model, Name)                                                       \
    struct Name##Foreign {                                                                 \
        Q_GADGET                                                                           \
        QML_FOREIGN(Model)                                                                 \
        QML_NAMED_ELEMENT(Name)                                                            \
        QML_SINGLETON                                                                      \
        QML_UNCREATABLE("Kodosi provides it.")                                             \
    };                                                                                     \
    inline void provide(QQmlEngine& engine, Model& model)                                  \
    {                                                                                      \
        engine.setExternalSingletonInstance("Kodosi.Models", #Name, &model);               \
    }

KODOSI_PROVIDED(kodosi::Workspace, AppState)
KODOSI_PROVIDED(kodosi::AccountModel, Account)
KODOSI_PROVIDED(kodosi::PeopleModel, People)
KODOSI_PROVIDED(kodosi::DevicesModel, Devices)
KODOSI_PROVIDED(kodosi::ProjectsModel, Projects)
KODOSI_PROVIDED(kodosi::DosiModel, Dosi)
KODOSI_PROVIDED(kodosi::SessionOpener, SessionOpener)
KODOSI_PROVIDED(kodosi::SessionActionsModel, SessionActions)
KODOSI_PROVIDED(kodosi::SharingModel, Sharing)
KODOSI_PROVIDED(kodosi::ConversationHistoryModel, ConversationHistory)
KODOSI_PROVIDED(kodosi::ProviderFilesModel, ProviderFiles)
KODOSI_PROVIDED(kodosi::AgentLauncherModel, Launcher)
KODOSI_PROVIDED(kodosi::AppearanceModel, Appearance)
KODOSI_PROVIDED(kodosi::DesktopSettings, DesktopSettings)
KODOSI_PROVIDED(kodosi::AppWindows, Windows)
KODOSI_PROVIDED(kodosi::StageModel, Stage)
KODOSI_PROVIDED(kodosi::WorkbenchModel, Workbench)
KODOSI_PROVIDED(kodosi::SessionCatalogModel, Sessions)
KODOSI_PROVIDED(kodosi::ShortcutsModel, Shortcuts)
KODOSI_PROVIDED(kodosi::SessionTilingLayoutModel, SessionTiling)
KODOSI_PROVIDED(kodosi::DesktopFileIntegration, DesktopFiles)
KODOSI_PROVIDED(kodosi::DesktopTray, Tray)
KODOSI_PROVIDED(kodosi::ApplicationLifecycleModel, ApplicationLifecycle)
KODOSI_PROVIDED(kodosi::TerminalSurfaceController, TerminalSurfaces)
KODOSI_PROVIDED(kodosi::Links, Links)
KODOSI_PROVIDED(kodosi::CanvasModel, Canvas)
KODOSI_PROVIDED(kodosi::CanvasFiles, CanvasFiles)
KODOSI_PROVIDED(kodosi::BrowserSettingsModel, BrowserSettings)
KODOSI_PROVIDED(kodosi::ScreenSharingModel, ScreenSharing)
KODOSI_PROVIDED(kodosi::Pipes, Pipes)
KODOSI_PROVIDED(kodosi::Notes, Notes)
KODOSI_PROVIDED(kodosi::SessionChats, Chats)
KODOSI_PROVIDED(kodosi::ChatProse, Markdown)
KODOSI_PROVIDED(kodosi::CanvasWeb, CanvasWeb)

#undef KODOSI_PROVIDED

struct DosiFileForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::DosiFile)
    QML_NAMED_ELEMENT(DosiFile)
    QML_UNCREATABLE("Kodosi provides it.")
};

struct SessionFactsForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::SessionFacts)
    QML_NAMED_ELEMENT(SessionFacts)
    QML_UNCREATABLE("The sessions of the list have their own.")
};

struct SessionChatForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::SessionChat)
    QML_NAMED_ELEMENT(SessionChat)
    QML_UNCREATABLE("A session's chat comes from Chats.")
};

struct StreamVideoForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::StreamVideo)
    QML_ANONYMOUS
};

struct BrowserVideoForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::BrowserVideo)
    QML_NAMED_ELEMENT(BrowserVideo)
};

struct ScreenVideoForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::ScreenVideo)
    QML_NAMED_ELEMENT(ScreenVideo)
};

struct AgentsLookForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::AgentsLook)
    QML_NAMED_ELEMENT(AgentsLook)
};

struct AgentsForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::Agents)
    QML_NAMED_ELEMENT(Agents)
    QML_SINGLETON
};

struct TerminalSettingsForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::TerminalSettings)
    QML_VALUE_TYPE(terminalSettings)
};

struct TerminalViewForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::TerminalView)
    QML_NAMED_ELEMENT(TerminalView)
};

struct AccessibilityScopeForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::AccessibilityScope)
    QML_NAMED_ELEMENT(AccessibilityScope)
};

struct KeyedListModelForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::KeyedListModel)
    QML_NAMED_ELEMENT(KeyedList)
};

struct LaunchDraftForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::LaunchDraft)
    QML_NAMED_ELEMENT(LaunchDraft)
    QML_UNCREATABLE("The launcher has one draft.")
};

struct UnsentWordsForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::UnsentWords)
    QML_NAMED_ELEMENT(UnsentWords)
    QML_UNCREATABLE("A place has its own words.")
};

struct ProjectPageForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::ProjectPage)
    QML_NAMED_ELEMENT(ProjectPage)
    QML_UNCREATABLE("A project has its own page.")
};

struct DraftAttachmentsForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::DraftAttachments)
    QML_NAMED_ELEMENT(Attachments)
    QML_UNCREATABLE("A draft has its own attachments.")
};

struct ChatTranscriptForeign {
    Q_GADGET
    QML_FOREIGN(kodosi::ChatTranscript)
    QML_NAMED_ELEMENT(Transcript)
    QML_UNCREATABLE("A conversation gives its own transcript.")
};
}
