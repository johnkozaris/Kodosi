set_source_files_properties(
    qml/Theme/KodosiTheme.qml
    qml/Theme/Identity.qml
    qml/Theme/Mentions.qml
    qml/Dosi/Fold.qml
    qml/Controls/Tip.qml
    qml/Controls/Prose.qml
    qml/Controls/KIconPaths.qml
    qml/Workbench/AgentOptions.qml
    qml/Workbench/DocumentViews.qml
    qml/Workbench/FileKinds.qml
    PROPERTIES QT_QML_SINGLETON_TYPE TRUE
)
set_source_files_properties(
    qml/Settings/GeneralSettings.qml
    qml/Settings/DeviceSettings.qml
    qml/Settings/AccountSettings.qml
    qml/Settings/SectionBar.qml
    qml/Settings/TerminalSettings.qml
    qml/Settings/ShortcutSettings.qml
    qml/Settings/AgentSettings.qml
    qml/Settings/AgentDefaults.qml
    qml/Settings/DosiSettings.qml
    qml/Settings/BrowserSettings.qml
    qml/Settings/DocumentSettings.qml
    PROPERTIES QT_QML_INTERNAL_TYPE TRUE
)

qt_add_library(kodosi-runtime STATIC
    runtime/CommandSink.cpp
    runtime/CommandSink.hpp
    runtime/RuntimeBridge.cpp
    runtime/RuntimeBridge.hpp
    runtime/RuntimeCall.cpp
    runtime/RuntimeCall.hpp
)

target_include_directories(kodosi-runtime
    PUBLIC
        "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_link_libraries(kodosi-runtime
    PUBLIC
        Qt6::Core
    PRIVATE
        Kodosi::RustRuntime
)

qt_add_library(kodosi-application STATIC
    app/AppLanguage.cpp
    app/AppLanguage.hpp
    app/ApplicationLifecycleModel.cpp
    app/ApplicationLifecycleModel.hpp
    app/AppActivation.cpp
    app/AppActivation.hpp
    logging/QtLogForwarder.cpp
    logging/QtLogForwarder.hpp
    presentation/AccountModel.cpp
    presentation/AccountModel.hpp
    presentation/AgentLauncherModel.cpp
    presentation/AgentLauncherModel.hpp
    presentation/AgentLauncherTasks.cpp
    presentation/AgentLauncherUsage.cpp
    presentation/Agents.cpp
    presentation/Agents.hpp
    presentation/AgentPictures.cpp
    presentation/AgentPictures.hpp
    presentation/ConversationHistoryModel.cpp
    presentation/ConversationHistoryModel.hpp
    presentation/DevicesModel.cpp
    presentation/DevicesModel.hpp
    presentation/DraftAttachments.cpp
    presentation/DraftAttachments.hpp
    presentation/KeyedListModel.cpp
    presentation/KeyedListModel.hpp
    presentation/LaunchDraft.cpp
    presentation/LaunchDraft.hpp
    presentation/Notes.cpp
    presentation/Notes.hpp
    presentation/ProjectContent.cpp
    presentation/ProjectsModel.cpp
    presentation/ProjectsModel.hpp
    presentation/PeopleModel.cpp
    presentation/PeopleModel.hpp
    presentation/ProviderFilesModel.cpp
    presentation/ProviderFilesModel.hpp
    presentation/ProviderQueries.cpp
    presentation/ProviderQueries.hpp
    presentation/SessionActionsModel.cpp
    presentation/SessionActionsModel.hpp
    presentation/SharingModel.cpp
    presentation/SharingModel.hpp
    presentation/TerminalSettings.hpp
    presentation/TerminalTypeAhead.cpp
    presentation/TerminalTypeAhead.hpp
    presentation/Workspace.cpp
    presentation/Workspace.hpp
    presentation/AppearanceModel.cpp
    presentation/AppearanceModel.hpp
    presentation/CanvasDocuments.cpp
    presentation/CanvasDocuments.hpp
    presentation/CanvasFiles.cpp
    presentation/CanvasFiles.hpp
    presentation/chat/ChatComposer.cpp
    presentation/chat/ChatDock.cpp
    presentation/chat/ChatDock.hpp
    presentation/chat/ChatImages.cpp
    presentation/chat/ChatImages.hpp
    presentation/chat/ChatPage.cpp
    presentation/chat/ChatPage.hpp
    presentation/chat/ChatProse.cpp
    presentation/chat/ChatProse.hpp
    presentation/chat/ChatSnapshot.cpp
    presentation/chat/ChatSnapshot.hpp
    presentation/chat/ChatSteps.cpp
    presentation/chat/ChatWords.cpp
    presentation/chat/ChatWords.hpp
    presentation/chat/SessionChat.cpp
    presentation/chat/SessionChat.hpp
    presentation/chat/SessionChats.cpp
    presentation/chat/SessionChats.hpp
    presentation/dosi/DosiFile.cpp
    presentation/dosi/DosiFile.hpp
    presentation/dosi/DosiItem.hpp
    presentation/dosi/DosiModel.cpp
    presentation/dosi/DosiModel.hpp
    presentation/dosi/DosiRows.cpp
    presentation/dosi/DosiWords.cpp
    presentation/dosi/DosiWords.hpp
    presentation/BrowserSettingsModel.cpp
    presentation/BrowserSettingsModel.hpp
    presentation/CanvasModel.cpp
    presentation/Link.cpp
    presentation/Link.hpp
    presentation/CanvasModel.hpp
    presentation/DesktopSettings.cpp
    presentation/DesktopSettings.hpp
    presentation/DesktopStateModel.cpp
    presentation/DesktopStateModel.hpp
    presentation/WindowPlace.cpp
    presentation/WindowPlace.hpp
    presentation/ScreenSharingModel.cpp
    presentation/ScreenSharingModel.hpp
    presentation/SessionCatalogModel.cpp
    presentation/SessionCatalogModel.hpp
    presentation/ShortcutsModel.cpp
    presentation/ShortcutsModel.hpp
    presentation/SessionTilingLayoutModel.cpp
    presentation/SessionTilingLayoutModel.hpp
)

target_include_directories(kodosi-application
    PUBLIC
        "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_link_libraries(kodosi-application
    PUBLIC
        Qt6::Core
        kodosi-runtime
    PRIVATE
        Kodosi::RustRuntime
        Qt6::Gui
        Qt6::GuiPrivate
        Qt6::Quick
)

qt_add_library(kodosi-desktop-integration STATIC
    platform/SessionNotifications.cpp
    platform/SessionNotifications.hpp
    platform/DesktopNotificationDriver.hpp
    platform/DesktopFileIntegration.cpp
    platform/DesktopFileIntegration.hpp
    platform/DesktopTray.cpp
    platform/DesktopTray.hpp
    platform/Presence.cpp
    platform/Presence.hpp
    platform/System.hpp
    ${KODOSI_PLATFORM_SOURCES}
)

target_include_directories(kodosi-desktop-integration
    PUBLIC
        "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_link_libraries(kodosi-desktop-integration
    PUBLIC
        Qt6::Core
        ${KODOSI_PLATFORM_LIBRARIES}
        kodosi-application
    PRIVATE
        Qt6::Gui
        Qt6::Widgets
)

if(LINUX)
    qt_generate_wayland_protocol_client_sources(kodosi-desktop-integration
        FILES "${CMAKE_CURRENT_SOURCE_DIR}/platform/linux/ext-idle-notify-v1.xml"
    )
endif()
if(WIN32)
    target_link_libraries(kodosi-desktop-integration PRIVATE Qt6::GuiPrivate)
endif()

qt_add_resources(kodosi-desktop-integration "tray"
    PREFIX "/kodosi"
    BASE platform
    FILES platform/kodosi-tray.svg
)

qt_add_library(kodosi-terminal-kernel STATIC
    accessibility/AccessibilityScope.cpp
    accessibility/AccessibilityScope.hpp
    terminal/TerminalAccessibility.cpp
    terminal/TerminalAccessibility.hpp
    terminal/GhosttyCall.hpp
    terminal/GhosttyTerminalKernel.cpp
    terminal/GhosttyTerminalKernel.hpp
    terminal/TerminalInbox.cpp
    terminal/TerminalInbox.hpp
    terminal/TerminalKeys.cpp
    terminal/TerminalKeys.hpp
    terminal/TerminalLink.cpp
    terminal/TerminalLink.hpp
    terminal/TerminalFrame.hpp
    terminal/TerminalFrameReader.cpp
    terminal/TerminalFrameReader.hpp
    terminal/TerminalImages.cpp
    terminal/TerminalImages.hpp
    terminal/TerminalRasterizer.cpp
    terminal/TerminalRasterizer.hpp
    terminal/TerminalSessionRegistry.cpp
    terminal/TerminalSessionRegistry.hpp
    terminal/TerminalStyle.hpp
    terminal/TerminalSurfaceController.cpp
    terminal/TerminalSurfaceController.hpp
    terminal/TerminalView.cpp
    terminal/TerminalViewAccessibility.cpp
    terminal/TerminalViewInput.cpp
    terminal/TerminalViewMouse.cpp
    terminal/TerminalViewRendering.cpp
    terminal/TerminalView.hpp
)

qt_add_library(kodosi-canvas-web STATIC
    canvas/BrowserSurface.cpp
    canvas/BrowserSurface.hpp
    canvas/BrowserSound.cpp
    canvas/BrowserSound.hpp
    canvas/BrowserVideo.cpp
    canvas/BrowserVideo.hpp
    canvas/KeptFeeds.cpp
    canvas/KeptFeeds.hpp
    canvas/ScreenVideo.cpp
    canvas/ScreenVideo.hpp
    canvas/StreamVideo.cpp
    canvas/StreamVideo.hpp
    canvas/VideoDecoder.cpp
    canvas/VideoDecoder.hpp
    canvas/VideoNode.cpp
    canvas/VideoNode.hpp
    canvas/VideoStream.cpp
    canvas/VideoStream.hpp
    canvas/ViewerKeys.cpp
    canvas/ViewerKeys.hpp
    canvas/CanvasImages.cpp
    canvas/CanvasImages.hpp
    canvas/CanvasWeb.cpp
    canvas/CanvasWeb.hpp
)

target_include_directories(kodosi-canvas-web
    PUBLIC
        "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_link_libraries(kodosi-canvas-web
    PUBLIC
        Qt6::Quick
        Qt6::WebEngineQuick
        kodosi-application
    PRIVATE
        Qt6::WebEngineCore
        Kodosi::RustRuntime
)

qt_add_shaders(kodosi-canvas-web "kodosi-video-shaders"
    BATCHABLE
    PREFIX "/kodosi/shaders"
    BASE canvas/shaders
    FILES
        canvas/shaders/video.vert
        canvas/shaders/video.frag
)
target_link_libraries(kodosi-canvas-web PRIVATE Qt6::GuiPrivate Qt6::Multimedia FFmpeg::avcodec FFmpeg::avutil)
if(WIN32)
    target_sources(kodosi-canvas-web PRIVATE canvas/VideoGpuWindows.cpp)
    target_link_libraries(kodosi-canvas-web PRIVATE d3d11 dxgi dxguid)
else()
    find_package(OpenGL REQUIRED COMPONENTS EGL)
    target_sources(kodosi-canvas-web PRIVATE canvas/VideoGpuLinux.cpp)
    target_link_libraries(kodosi-canvas-web PRIVATE OpenGL::EGL FFmpeg::va)
endif()

qt_add_library(kodosi-qml-models STATIC)
qt_add_qml_module(kodosi-qml-models
    URI Kodosi.Models
    VERSION 1.0
    OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/Kodosi/Models"
    DEPENDENCIES
        QtQuick
        QtWebEngine
    SOURCES
        app/QmlModelTypes.hpp
)

target_include_directories(kodosi-qml-models
    PRIVATE
        "${CMAKE_CURRENT_SOURCE_DIR}/app"
)

target_link_libraries(kodosi-qml-models
    PUBLIC
        Qt6::Qml
        kodosi-desktop-integration
        kodosi-application
        kodosi-canvas-web
        kodosi-terminal-kernel
)

target_include_directories(kodosi-terminal-kernel PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")

target_link_libraries(kodosi-terminal-kernel
    PUBLIC
        Qt6::Core
        Qt6::Gui
        Qt6::Quick
        kodosi-application
    PRIVATE
        Qt6::QuickPrivate
        Kodosi::RustRuntime
        kodosi-ghostty-vt
)

qt_add_executable(kodosi-qt
    app/main.cpp
)

qt_add_library(kodosi-ui STATIC)
if(NOT CMAKE_BUILD_TYPE STREQUAL "Release")
    set_target_properties(kodosi-ui PROPERTIES QT_QMLCACHEGEN_ARGUMENTS "--only-bytecode")
endif()
qt_add_qml_module(kodosi-ui
    URI Kodosi
    OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/Kodosi"
    VERSION 1.0
    DEPENDENCIES
        Kodosi.Models
        QtWebChannel
    SOURCES
        controls/KeyRecorder.cpp
        controls/KeyRecorder.hpp
        controls/LightTrack.cpp
        controls/LightTrack.hpp
        controls/SignClock.cpp
        controls/SignClock.hpp
    QML_FILES
        qml/Main.qml
        qml/Screens/PeopleView.qml
        qml/Screens/BlockPersonDialog.qml
        qml/Screens/ReportPersonDialog.qml
        qml/Screens/ReportReceived.qml
        qml/Screens/IssuePicker.qml
        qml/Screens/RepositoryPicker.qml
        qml/Screens/ProjectsView.qml
        qml/Screens/ProjectContent.qml
        qml/Screens/ProjectSkeleton.qml
        qml/Screens/ProjectConversation.qml
        qml/Screens/ProjectTasks.qml
        qml/Screens/ProjectRepositories.qml
        qml/Settings/SettingsView.qml
        qml/Settings/GeneralSettings.qml
        qml/Settings/DeviceSettings.qml
        qml/Settings/AccountSettings.qml
        qml/Settings/SectionBar.qml
        qml/Settings/TerminalSettings.qml
        qml/Settings/ShortcutSettings.qml
        qml/Settings/AgentSettings.qml
        qml/Settings/AgentDefaults.qml
        qml/Settings/BrowserSettings.qml
        qml/Settings/DocumentSettings.qml
        qml/Settings/DosiSettings.qml
        qml/Chat/ChatAskCard.qml
        qml/Chat/ChatActivity.qml
        qml/Chat/ChatDock.qml
        qml/Chat/ChatFacts.qml
        qml/Chat/ChatFiles.qml
        qml/Chat/ChatHandOff.qml
        qml/Chat/ChatPeerMenu.qml
        qml/Chat/ChangedFiles.qml
        qml/Chat/ChatPeerMessage.qml
        qml/Chat/DraftTray.qml
        qml/Chat/StepRail.qml
        qml/Chat/TrailFold.qml
        qml/Chat/TrailHeader.qml
        qml/Chat/TrailThought.qml
        qml/Chat/ChatPictureViewer.qml
        qml/Chat/ChatPictures.qml
        qml/Chat/ChatSettings.qml
        qml/Chat/ChatStep.qml
        qml/Chat/ChatFindBar.qml
        qml/Chat/ChatList.qml
        qml/Chat/ChatMessageMenu.qml
        qml/Chat/ChatTrace.qml
        qml/Chat/ChatThread.qml
        qml/Chat/ChatWork.qml
        qml/Chat/ChatWorkSign.qml
        qml/Chat/SessionChatView.qml
        qml/Controls/LocalWebView.qml
        qml/Controls/EditorWebView.qml
        qml/Controls/AccountMark.qml
        qml/Controls/AgentProse.qml
        qml/Controls/Arrive.qml
        qml/Controls/ChangeLines.qml
        qml/Controls/CodeWell.qml
        qml/Controls/ComposerBox.qml
        qml/Controls/ComposerInput.qml
        qml/Controls/EditorScrollView.qml
        qml/Controls/CopyKey.qml
        qml/Controls/DayDivider.qml
        qml/Controls/LatestKey.qml
        qml/Controls/MentionList.qml
        qml/Controls/SuggestionList.qml
        qml/Controls/MentionText.qml
        qml/Controls/PersonBubble.qml
        qml/Controls/Prose.qml
        qml/Controls/ComposerActions.qml
        qml/Controls/Cue.qml
        qml/Controls/DosiFace.qml
        qml/Controls/Spinner.qml
        qml/Controls/WorkingLabel.qml
        qml/Dosi/DosiCanvas.qml
        qml/Dosi/DosiComposer.qml
        qml/Dosi/DosiFold.qml
        qml/Dosi/DosiIsland.qml
        qml/Dosi/DosiKeys.qml
        qml/Dosi/DosiMini.qml
        qml/Dosi/DosiNewChat.qml
        qml/Dosi/DosiPanel.qml
        qml/Dosi/DosiQuestion.qml
        qml/Dosi/DosiRow.qml
        qml/Dosi/DosiSidebarFace.qml
        qml/Dosi/DosiSteps.qml
        qml/Dosi/DosiThread.qml
        qml/Dosi/DosiTouch.qml
        qml/Dosi/Fold.qml
        qml/Dosi/FoldSpot.qml
        qml/Controls/ActivityLine.qml
        qml/Controls/AgentInstallKey.qml
        qml/Controls/AgentMark.qml
        qml/Controls/AvatarStack.qml
        qml/Controls/Bezel.qml
        qml/Controls/BreathingDot.qml
        qml/Controls/CardGrid.qml
        qml/Controls/CodeKeys.qml
        qml/Controls/CountBadge.qml
        qml/Controls/CursorBlock.qml
        qml/Controls/DashedSlot.qml
        qml/Controls/DropSlot.qml
        qml/Controls/EffortBars.qml
        qml/Controls/EmptyState.qml
        qml/Controls/HelperMarks.qml
        qml/Controls/IconTile.qml
        qml/Controls/IconWell.qml
        qml/Controls/Initials.qml
        qml/Controls/KButton.qml
        qml/Controls/KFocusIndicator.qml
        qml/Controls/KDialog.qml
        qml/Controls/KDialogButtons.qml
        qml/Controls/KIcon.qml
        qml/Controls/KIconButton.qml
        qml/Controls/KIconPaths.qml
        qml/Controls/KKey.qml
        qml/Controls/KMenuSeparator.qml
        qml/Controls/KSheet.qml
        qml/Controls/FoldTriangle.qml
        qml/Controls/Squash.qml
        qml/Controls/Tip.qml
        qml/Controls/KMenu.qml
        qml/Controls/KMenuItem.qml
        qml/Controls/KPicker.qml
        qml/Controls/KPopover.qml
        qml/Controls/KReadOnlyText.qml
        qml/Controls/KScrollBar.qml
        qml/Controls/KScrollView.qml
        qml/Controls/KSearchField.qml
        qml/Controls/KSpinBox.qml
        qml/Controls/KSwitch.qml
        qml/Controls/KTextField.qml
        qml/Controls/LightRim.qml
        qml/Controls/ListGroup.qml
        qml/Controls/ListRow.qml
        qml/Controls/SwitchRow.qml
        qml/Controls/NewDot.qml
        qml/Controls/NoticePill.qml
        qml/Controls/PersonAvatar.qml
        qml/Controls/Caption.qml
        qml/Controls/Footnote.qml
        qml/Controls/PlainLabel.qml
        qml/Controls/ProblemNote.qml
        qml/Controls/ProgressRing.qml
        qml/Controls/Raised.qml
        qml/Controls/ReconnectingNotice.qml
        qml/Controls/ScanCode.qml
        qml/Controls/RollingText.qml
        qml/Controls/ProjectSigil.qml
        qml/Controls/SegmentedPill.qml
        qml/Controls/SelectionPill.qml
        qml/Controls/SessionPlace.qml
        qml/Controls/ShareBadge.qml
        qml/Controls/ShimmerText.qml
        qml/Controls/SlotMark.qml
        qml/Controls/Squircle.qml
        qml/Controls/StatusSign.qml
        qml/Controls/StepMark.qml
        qml/Controls/Tag.qml
        qml/Controls/ChangeCount.qml
        qml/Controls/NamePicker.qml
        qml/Controls/TrailChip.qml
        qml/Controls/SessionDragSource.qml
        qml/Controls/SessionDropArea.qml
        qml/Controls/UsageDial.qml
        qml/Controls/UsageRing.qml
        qml/Controls/Well.qml
        qml/Controls/Wordmark.qml
        qml/Shell/AboutDialog.qml
        qml/Shell/BranchPopover.qml
        qml/Shell/CommandPalette.qml
        qml/Shell/DeviceApproval.qml
        qml/Shell/FoldMarks.qml
        qml/Shell/KeepRunningQuestion.qml
        qml/Shell/KeyboardRest.qml
        qml/Shell/MachinesSheet.qml
        qml/Shell/NotesPage.qml
        qml/Shell/NotesWindow.qml
        qml/Shell/QuitDialog.qml
        qml/Shell/SharingApprovalDialog.qml
        qml/Shell/Sidebar.qml
        qml/Shell/SidebarComputer.qml
        qml/Shell/SidebarInvitation.qml
        qml/Shell/SidebarList.qml
        qml/Shell/SidebarMenu.qml
        qml/Shell/SidebarProject.qml
        qml/Shell/SidebarRail.qml
        qml/Shell/SidebarSection.qml
        qml/Shell/SidebarSession.qml
        qml/Shell/SignInSheet.qml
        qml/Shell/SignInTrack.qml
        qml/Shell/SignOutDialog.qml
        qml/Shell/StartupOverlay.qml
        qml/Shell/UsageMenu.qml
        qml/Shell/WindowControls.qml
        qml/Theme/Identity.qml
        qml/Theme/KodosiTheme.qml
        qml/Theme/Look.qml
        qml/Theme/Mentions.qml
        qml/Workbench/AdblockKey.qml
        qml/Workbench/AgentChoiceMenu.qml
        qml/Workbench/AgentChoice.qml
        qml/Workbench/AgentLauncher.qml
        qml/Workbench/ModelChoices.qml
        qml/Workbench/AgentOptions.qml
        qml/Workbench/CanvasBody.qml
        qml/Workbench/CanvasBrowser.qml
        qml/Workbench/CanvasSwitch.qml
        qml/Workbench/CanvasDocument.qml
        qml/Workbench/CanvasFile.qml
        qml/Workbench/CanvasPage.qml
        qml/Workbench/CanvasFilesRow.qml
        qml/Workbench/CanvasPanel.qml
        qml/Workbench/CanvasShelf.qml
        qml/Workbench/FileKinds.qml
        qml/Workbench/CanvasPointer.qml
        qml/Workbench/CanvasScreen.qml
        qml/Workbench/DocumentViews.qml
        qml/Workbench/CanvasStage.qml
        qml/Workbench/ChoiceStrip.qml
        qml/Workbench/ClipboardNote.qml
        qml/Workbench/ClipboardReadDialog.qml
        qml/Workbench/CloseSessionDialog.qml
        qml/Workbench/ContextMeter.qml
        qml/Workbench/EffortMeter.qml
        qml/Workbench/HistoryView.qml
        qml/Workbench/JoinCard.qml
        qml/Workbench/LauncherAccountKey.qml
        qml/Workbench/LauncherComputer.qml
        qml/Workbench/LauncherDropdown.qml
        qml/Workbench/LauncherFolders.qml
        qml/Workbench/LauncherPrompt.qml
        qml/Workbench/LauncherModelKey.qml
        qml/Workbench/LauncherModesKey.qml
        qml/Workbench/LauncherSheet.qml
        qml/Workbench/LauncherTabs.qml
        qml/Workbench/MenuDivider.qml
        qml/Workbench/LinkDialog.qml
        qml/Workbench/Meter.qml
        qml/Workbench/ModeRow.qml
        qml/Workbench/OfflineSessionDialog.qml
        qml/Workbench/PickerKey.qml
        qml/Workbench/PickerMenu.qml
        qml/Workbench/PickerList.qml
        qml/Workbench/RemoveKey.qml
        qml/Workbench/SendingCard.qml
        qml/Workbench/SessionDetails.qml
        qml/Workbench/ShareSheet.qml
        qml/Workbench/StageOverview.qml
        qml/Workbench/SessionActionsMenu.qml
        qml/Workbench/SessionKeys.qml
        qml/Workbench/SessionDivider.qml
        qml/Workbench/SessionStage.qml
        qml/Workbench/SessionTile.qml
        qml/Workbench/TileNote.qml
        qml/Workbench/TileNotice.qml
        qml/Workbench/WindowControl.qml
        qml/Workbench/VideoCover.qml
    RESOURCES
        qml/assets/kodosi-mark.png
        qml/assets/kodosi-wordmark.png
        qml/assets/providers/antigravity-dark.svg
        qml/assets/providers/claude-mark.svg
        qml/assets/providers/copilot-dark.svg
        qml/assets/providers/codex-dark.svg
        qml/assets/providers/cursor-dark.svg
        qml/assets/providers/opencode-dark.svg
)

target_link_libraries(kodosi-ui PUBLIC Qt6::Quick Qt6::QuickControls2 Qt6::WebEngineQuick kodosi-qml-modelsplugin
    PRIVATE Qt6::GuiPrivate)
target_include_directories(kodosi-ui PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/controls")
set_source_files_properties(controls/KeyRecorder.cpp controls/LightTrack.cpp controls/SignClock.cpp
    PROPERTIES COMPILE_OPTIONS "${KODOSI_COMPILE_OPTIONS}")

target_link_libraries(kodosi-qt
    PRIVATE
        Kodosi::RustRuntime
        Qt6::Core
        Qt6::Gui
        Qt6::Qml
        Qt6::Quick
        Qt6::WebChannelQuick
        Qt6::Widgets
        kodosi-desktop-integration
        kodosi-application
        kodosi-terminal-kernel
        kodosi-canvas-web
        kodosi-qml-modelsplugin
        kodosi-uiplugin
)

set(KODOSI_LANGUAGES de el es fr it ja ko zh_CN)
list(TRANSFORM KODOSI_LANGUAGES REPLACE "^(.+)$" "${CMAKE_CURRENT_SOURCE_DIR}/../i18n/kodosi_\\1.ts"
    OUTPUT_VARIABLE KODOSI_TS_FILES)
set(KODOSI_PLURALS_TS_FILE "${CMAKE_CURRENT_SOURCE_DIR}/../i18n/kodosi_en.ts")
qt_add_lupdate(
    TS_FILES ${KODOSI_TS_FILES}
    PLURALS_TS_FILE "${KODOSI_PLURALS_TS_FILE}"
    SOURCE_TARGETS kodosi-qt kodosi-ui kodosi-application kodosi-qml-models kodosi-desktop-integration
        kodosi-canvas-web kodosi-terminal-kernel kodosi-runtime
    LUPDATE_TARGET kodosi-translations-update
    OPTIONS -no-obsolete -locations none
    NO_GLOBAL_TARGET
)
set(KODOSI_TS_CHECK_DIR "${CMAKE_CURRENT_BINARY_DIR}/translations-check")
list(TRANSFORM KODOSI_LANGUAGES REPLACE "^(.+)$" "${KODOSI_TS_CHECK_DIR}/kodosi_\\1.ts"
    OUTPUT_VARIABLE KODOSI_TS_CHECK_FILES)
add_custom_target(kodosi-translations-check-copy
    COMMAND "${CMAKE_COMMAND}" -E rm -rf "${KODOSI_TS_CHECK_DIR}"
    COMMAND "${CMAKE_COMMAND}" -E make_directory "${KODOSI_TS_CHECK_DIR}"
    COMMAND "${CMAKE_COMMAND}" -E copy ${KODOSI_TS_FILES} "${KODOSI_PLURALS_TS_FILE}" "${KODOSI_TS_CHECK_DIR}"
)
qt_add_lupdate(
    TS_FILES ${KODOSI_TS_CHECK_FILES}
    PLURALS_TS_FILE "${KODOSI_TS_CHECK_DIR}/kodosi_en.ts"
    SOURCE_TARGETS kodosi-qt kodosi-ui kodosi-application kodosi-qml-models kodosi-desktop-integration
        kodosi-canvas-web kodosi-terminal-kernel kodosi-runtime
    LUPDATE_TARGET kodosi-translations-check
    OPTIONS -no-obsolete -locations none
    NO_GLOBAL_TARGET
)
add_dependencies(kodosi-translations-check kodosi-translations-check-copy)
qt_add_lrelease(
    TS_FILES ${KODOSI_TS_FILES} "${KODOSI_PLURALS_TS_FILE}"
    QM_FILES_OUTPUT_VARIABLE KODOSI_QM_FILES
    LRELEASE_TARGET kodosi-translations-release
    NO_GLOBAL_TARGET
)
qt_add_resources(kodosi-qt kodosi-fonts
    PREFIX /kodosi/fonts
    BASE "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts"
    BIG_RESOURCES
    FILES
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNF-Regular.otf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNF-Medium.otf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNF-SemiBold.otf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNF-Bold.otf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNF-Heavy.otf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNFMono-Regular.ttf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNFMono-Bold.ttf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNFMono-Italic.ttf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNFMono-BoldItalic.ttf"
)
qt_add_resources(kodosi-qt kodosi-canvas
    PREFIX /kodosi/canvas
    BASE "${KODOSI_RUNTIME_ROOT}/clients/assets/canvas"
    FILES "${KODOSI_RUNTIME_ROOT}/clients/assets/canvas/selection.js"
)
qt_add_resources(kodosi-qt kodosi-translations
    PREFIX /i18n
    BASE "${CMAKE_CURRENT_BINARY_DIR}"
    FILES ${KODOSI_QM_FILES}
)
set(KODOSI_QT_LANGUAGES "")
foreach(language IN LISTS KODOSI_LANGUAGES)
    if(EXISTS "${QT6_INSTALL_PREFIX}/${QT6_INSTALL_TRANSLATIONS}/qtbase_${language}.qm")
        list(APPEND KODOSI_QT_LANGUAGES "${language}")
    endif()
endforeach()
string(REPLACE "_" "-" KODOSI_CHROMIUM_LANGUAGES "en-US;${KODOSI_LANGUAGES}")

target_compile_definitions(kodosi-runtime
    PUBLIC
        QT_ENABLE_STRICT_MODE_UP_TO=0x060C00
        QT_NO_CAST_FROM_ASCII
)
target_compile_definitions(kodosi-qt PRIVATE KODOSI_VERSION="${PROJECT_VERSION}")
foreach(target kodosi-runtime kodosi-application kodosi-desktop-integration kodosi-terminal-kernel kodosi-canvas-web kodosi-qt)
    target_compile_options(${target} PRIVATE "$<$<COMPILE_LANGUAGE:CXX>:${KODOSI_COMPILE_OPTIONS}>")
endforeach()

add_custom_target(kodosi-qt-host-program ALL
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${KODOSI_RUNTIME_CLI}"
        "$<TARGET_FILE_DIR:kodosi-qt>/${KODOSI_RUNTIME_CLI_NAME}"
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${KODOSI_SCREEN_HELPER}"
        "$<TARGET_FILE_DIR:kodosi-qt>/${KODOSI_SCREEN_HELPER_NAME}"
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${KODOSI_DESKTOP_HELPER}" "${KODOSI_DESKTOP_DIGEST}"
        "$<TARGET_FILE_DIR:kodosi-qt>"
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${KODOSI_AGENT_BROWSER}"
        "$<TARGET_FILE_DIR:kodosi-qt>/${KODOSI_AGENT_BROWSER_NAME}"
    COMMAND "${CMAKE_COMMAND}" -E copy_directory "${KODOSI_DOCUMENT_VIEWS}"
        "$<TARGET_FILE_DIR:kodosi-qt>/DocumentViews"
    COMMAND "${CMAKE_COMMAND}" -E copy_directory "${KODOSI_NOTES_VIEWS}"
        "$<TARGET_FILE_DIR:kodosi-qt>/NotesViews"
    COMMENT "Placing the kodosi program, Kodosi Screen, agent-browser and the views next to the app"
    VERBATIM
)
add_dependencies(kodosi-qt-host-program kodosi-qt kodosi-runtime-library-build kodosi-screen-helper-build
    kodosi-desktop-helper-build kodosi-agent-browser-build kodosi-views-build)

kodosi_install(kodosi-qt)

