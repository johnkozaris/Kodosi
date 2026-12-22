use super::{
    Command, MAX_COMMAND_BYTES, MESSAGE_MAX_BYTES, MeetingAction, MeetingReport, PushEnvironment,
    PushPlatform, REPORT_NOTE_BYTES, ResizeIdentity, StartSize, parse_id,
};
use crate::agents::{AgentChoiceChange, AgentStart};
use crate::identity::friends::parse_invite;
use crate::{Error, Result};

const DEVICE_CODE_BYTES: usize = 256;
const MOST_WINDOW_WORDS: usize = 512;

fn is_bare_key(choice: &str) -> bool {
    let mut characters = choice.trim().chars();
    characters
        .next()
        .is_some_and(|character| character.is_ascii())
        && characters.next().is_none()
}

fn validate_participants(users: &[String]) -> Result<()> {
    if users.len() > 64 {
        return Err(Error::Invalid("too many shared participants".into()));
    }
    let mut ids = std::collections::BTreeSet::new();
    for user in users {
        if !ids.insert(parse_id(user)?) {
            return Err(Error::Invalid("shared participants must be unique".into()));
        }
    }
    Ok(())
}

impl Command {
    fn validate_resource_ids(&self) -> Result<()> {
        match self {
            Self::RenameSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::CloseSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::InterruptSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::ContinueSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::ShowChanges {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::RunInSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Input {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Paste {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Message {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Read {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::ShareSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::LeaveSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::HideSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::AttachSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Focus {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Blur {
                expected_runtime_incarnation_id,
                ..
            } => {
                parse_id(expected_runtime_incarnation_id)?;
            }
            _ => {}
        }
        match self {
            Self::AttachSession {
                project_id: Some(project_id),
                ..
            }
            | Self::ListRepositories {
                project_id: Some(project_id),
                ..
            }
            | Self::RenameProject { project_id, .. }
            | Self::DeleteProject { project_id, .. }
            | Self::OpenProject { project_id, .. }
            | Self::ShowProject { project_id, .. }
            | Self::SeeProject { project_id, .. }
            | Self::MarkProject { project_id, .. }
            | Self::LeaveProject { project_id, .. } => {
                parse_id(project_id)?;
            }
            Self::InviteProject {
                project_id,
                user_id,
                ..
            }
            | Self::RemoveProjectMember {
                project_id,
                user_id,
                ..
            } => {
                parse_id(project_id)?;
                parse_id(user_id)?;
            }
            Self::AcceptProject { invitation_id, .. }
            | Self::RejectProject { invitation_id, .. } => {
                parse_id(invitation_id)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn validate_provider(&self) -> Result<()> {
        match self {
            Self::DiscoverConversations {
                working_directory,
                cursor,
                limit,
                max_bytes,
                ..
            } => {
                if let Some(directory) = working_directory {
                    directory_input(directory)?;
                }
                if let Some(cursor) = cursor {
                    text(cursor, "cursor", 128)?;
                }
                bound(*limit, 100, "limit")?;
                bound(*max_bytes, 512 * 1024, "maxBytes")?;
            }
            Self::ReadConversation {
                working_directory,
                native_conversation_id,
                limit,
                max_bytes,
                ..
            } => {
                directory_input(working_directory)?;
                parse_id(native_conversation_id)?;
                bound(*limit, 500, "limit")?;
                bound(*max_bytes, 1024 * 1024, "maxBytes")?;
            }
            Self::InspectProvider {
                working_directory: Some(directory),
                ..
            }
            | Self::ListFolders {
                path: Some(directory),
                ..
            } => directory_input(directory)?,
            _ => {}
        }
        Ok(())
    }

    fn validate_canvas(&self) -> Result<()> {
        match self {
            Self::CanvasDesktop {
                tool,
                expected_runtime_incarnation_id,
                ..
            } => {
                parse_id(expected_runtime_incarnation_id)?;
                if !tool.valid() {
                    return Err(Error::Invalid("Invalid desktop request.".into()));
                }
            }
            Self::CanvasShow {
                paths,
                address,
                browser,
                screen,
                folder,
                ..
            } => {
                if (paths.is_empty() && address.is_none() && !browser && screen.is_none())
                    || paths.len() > crate::canvas::MOST_PATHS
                {
                    return Err(Error::Invalid(format!(
                        "Show 1 to {} files, an address, the browser or the screen.",
                        crate::canvas::MOST_PATHS
                    )));
                }
                if let Some(crate::canvas::ScreenShown::Window { words }) = screen
                    && (words.trim().is_empty() || words.len() > MOST_WINDOW_WORDS)
                {
                    return Err(Error::Invalid(format!(
                        "Name the window in 1 to {MOST_WINDOW_WORDS} bytes of its app or title."
                    )));
                }
                for path in paths {
                    absolute_input(path, "file")?;
                }
                if let Some(address) = address
                    && !crate::canvas::is_address(address)
                {
                    return Err(Error::Invalid(
                        "Show a web address (http or https) or a file address (file).".to_owned(),
                    ));
                }
                absolute_input(folder, "working directory")?;
            }
            Self::CanvasBrowse {
                folder, arguments, ..
            }
            | Self::CanvasDocument {
                folder, arguments, ..
            } => {
                absolute_input(folder, "working directory")?;
                if arguments.len() > crate::canvas::MOST_ARGUMENTS
                    || arguments.iter().any(|argument| {
                        argument.len() > MAX_COMMAND_BYTES / 2 || argument.contains('\0')
                    })
                {
                    let kind = if matches!(self, Self::CanvasBrowse { .. }) {
                        "browser"
                    } else {
                        "document"
                    };
                    return Err(Error::Invalid(format!(
                        "The {kind} command has too many or too long words."
                    )));
                }
            }
            Self::DocumentOpen { pipe, key, .. } => {
                parse_id(pipe)?;
                text(key, "file", 4096)?;
            }
            Self::DocumentSend { pipe, data, .. } => {
                parse_id(pipe)?;
                if data.len() > crate::canvas::ENCODED_PART_BYTES {
                    return Err(Error::Invalid("The document part is too long.".to_owned()));
                }
            }
            Self::DocumentClose { pipe, .. } => {
                parse_id(pipe)?;
            }
            Self::ChatSend {
                pipe,
                destination,
                message_id,
                prompt_for,
                pictures,
                files,
                ..
            } => {
                parse_id(pipe)?;
                parse_id(destination)?;
                if let Some(target) = prompt_for {
                    parse_id(&target.incarnation_id)?;
                    if !pictures.is_empty() || !files.is_empty() {
                        return Err(Error::Invalid(
                            "A saved prompt contains text only.".to_owned(),
                        ));
                    }
                }
                if !crate::chat::is_message_id(message_id) {
                    return Err(Error::Invalid(format!(
                        "A message id has 1 to {} bytes.",
                        crate::chat::MOST_MESSAGE_ID
                    )));
                }
                message_files(pictures, files)?;
            }
            Self::ChatPicture { pipe, name, .. } => {
                parse_id(pipe)?;
                if !crate::terminal::is_picture_name(name) {
                    return Err(Error::Invalid(
                        "Name a picture of the chat as the chat names it.".to_owned(),
                    ));
                }
            }
            Self::SaveDraft {
                session_id, key, ..
            }
            | Self::AppendDraft {
                session_id, key, ..
            } => {
                parse_id(session_id)?;
                if crate::hex::hash_from_hex(key).is_none() {
                    return Err(Error::Invalid("Invalid conversation key.".to_owned()));
                }
            }
            Self::CanvasAsk { request, .. } if !request.is_valid() => {
                return Err(Error::Invalid(
                    "The canvas request is not valid.".to_owned(),
                ));
            }
            _ => {}
        }
        Ok(())
    }

    fn validate_dosi(&self) -> Result<()> {
        use crate::dosi::{
            MAX_ANSWER_BYTES, MAX_INSTRUCTIONS_BYTES, MAX_MESSAGE_BYTES, MAX_OPTION_BYTES,
            MAX_OPTIONS, MAX_QUESTION_BYTES,
        };
        match self {
            Self::DosiSend {
                text,
                context,
                device,
                pictures,
                files,
                ..
            } => {
                message_files(pictures, files)?;
                if !text.is_empty() || pictures.is_empty() && files.is_empty() {
                    writing(text, "message", MAX_MESSAGE_BYTES)?;
                }
                if let Some(context) = context {
                    for id in [&context.terminal, &context.project].into_iter().flatten() {
                        parse_id(id)?;
                    }
                }
                if let Some(device) = device {
                    parse_id(device)?;
                }
            }
            Self::DosiUnqueue { queued_id: id, .. }
            | Self::DosiRead { item_id: id, .. }
            | Self::DosiHistory { before: id, .. } => {
                parse_id(id)?;
            }
            Self::DosiAnswer {
                item_id, choices, ..
            } => {
                parse_id(item_id)?;
                if choices.is_empty() || choices.len() > MAX_OPTIONS + 1 {
                    return Err(Error::Refused(text!(
                        "Choose one to eight answers, and add at most one of your own."
                    )));
                }
                for choice in choices {
                    text(choice, "answer", MAX_ANSWER_BYTES)?;
                    if choice.trim().is_empty() {
                        return Err(Error::Refused(text!("An answer cannot be empty.")));
                    }
                }
            }
            Self::DosiAsk {
                token,
                question,
                options,
                keys,
                terminal,
                ..
            } => {
                parse_id(token)?;
                text(question, "question", MAX_QUESTION_BYTES)?;
                if options.is_empty() || options.len() > MAX_OPTIONS {
                    return Err(Error::Invalid("Give one to eight choices.".to_owned()));
                }
                let mut seen = std::collections::BTreeSet::new();
                for option in options {
                    text(option, "choice", MAX_OPTION_BYTES)?;
                    if !seen.insert(option) {
                        return Err(Error::Invalid("Each choice must be different.".to_owned()));
                    }
                }
                if !keys.is_empty() && (terminal.is_none() || keys.len() != options.len()) {
                    return Err(Error::Invalid(
                        "Give the keys of every choice, and the session they go to.".to_owned(),
                    ));
                }
                if terminal.is_some() && options.iter().any(|option| is_bare_key(option)) {
                    return Err(Error::Invalid(
                        "Give each choice the words that the person reads, = and what to type, as Allow=y."
                            .to_owned(),
                    ));
                }
                for typed in keys {
                    if typed.len() > MAX_OPTION_BYTES || typed.chars().any(char::is_control) {
                        return Err(Error::Invalid(format!(
                            "keys must contain at most {MAX_OPTION_BYTES} bytes without control characters"
                        )));
                    }
                }
                if let Some(terminal) = terminal {
                    parse_id(terminal)?;
                }
            }
            Self::DosiSearch { words, .. } => {
                text(words, "words", MAX_QUESTION_BYTES)?;
                if words.trim().is_empty() {
                    return Err(Error::Invalid("Give the words to find.".to_owned()));
                }
            }
            Self::DosiWriteInstructions {
                text: Some(instructions),
                ..
            } if instructions.trim().is_empty() => {}
            Self::DosiWriteInstructions {
                text: Some(instructions),
                ..
            } => writing(instructions, "instructions", MAX_INSTRUCTIONS_BYTES)?,
            Self::DosiWriteMemory {
                text: Some(memory), ..
            } => crate::dosi::check_memory(memory)?,
            _ => {}
        }
        Ok(())
    }

    fn validate_meeting(&self) -> Result<()> {
        if let Self::MeetingStart {
            target: Some(target),
            ..
        }
        | Self::MeetingControl {
            target: Some(target),
            ..
        } = self
        {
            parse_id(&target.session_id)?;
            parse_id(&target.incarnation_id)?;
        }
        match self {
            Self::MeetingControl {
                action:
                    MeetingAction::Start {
                        source,
                        everyone_knows,
                        ..
                    },
                ..
            } => {
                check_source(source)?;
                if !everyone_knows {
                    return Err(Error::Invalid(
                        "Confirm that everyone knows about the transcript.".to_owned(),
                    ));
                }
            }
            Self::MeetingReply { ticket, report, .. } => {
                parse_id(ticket)?;
                match report {
                    MeetingReport::Sources { apps } => {
                        if apps.len() > 256 {
                            return Err(Error::Invalid("Too many meeting sources.".to_owned()));
                        }
                        for app in apps {
                            check_source(app)?;
                        }
                    }
                    MeetingReport::Recording { source, file } => {
                        check_source(source)?;
                        absolute_input(file, "transcript")?;
                    }
                    MeetingReport::Failed { message } => text(message, "message", 4096)?,
                    _ => {}
                }
            }
            Self::MeetingStart {
                source,
                utc_offset_minutes,
                ..
            } => {
                check_source(source)?;
                if !(-720..=840).contains(utc_offset_minutes) {
                    return Err(Error::Invalid("Give a valid time zone offset.".to_owned()));
                }
            }
            Self::MeetingHeard {
                call, words, until, ..
            } => {
                parse_id(call)?;
                let fits = words.len() <= MAX_LISTEN_WORDS
                    && *until <= MAX_LISTEN_TIME
                    && words.iter().all(|word| {
                        word.text.len() <= MAX_LISTEN_WORD_BYTES
                            && word.start <= word.end
                            && word.end <= MAX_LISTEN_TIME
                    });
                if !fits {
                    return Err(Error::Invalid(
                        "Give the words of a call in small parts, each with its times.".to_owned(),
                    ));
                }
            }
            Self::MeetingStop { call, .. } => {
                parse_id(call)?;
            }
            _ => {}
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if let Self::ActInProject {
            project_id, action, ..
        } = self
        {
            parse_id(project_id)?;
            action.validate()?;
        }
        parse_id(self.request_id())?;
        if let Some(id) = self.session_id() {
            parse_id(id)?;
        }
        match self {
            Self::CreateSession { name, .. } if name.is_empty() => {}
            Self::CreateSession { name, .. }
            | Self::RenameSession { name, .. }
            | Self::CreateProject { name, .. }
            | Self::RenameProject { name, .. } => {
                text(name, "name", 128)?;
                text(name.trim(), "name", 128)?;
            }
            Self::RunInSession { command, agent, .. } => {
                if let Some(command) = command {
                    text(command, "command", 1024)?;
                    text(command.trim(), "command", 1024)?;
                }
                if let Some(agent) = agent {
                    agent_start(agent)?;
                }
            }
            Self::Visible { session_ids, .. } => {
                if session_ids.len() > 256 {
                    return Err(Error::Invalid(
                        "Name at most 256 visible sessions.".to_owned(),
                    ));
                }
                for id in session_ids {
                    parse_id(id)?;
                }
            }
            Self::ArrangeSessions { session_ids, .. } => {
                if session_ids.len() > 128 {
                    return Err(Error::Invalid("Arrange at most 128 sessions.".to_owned()));
                }
                for id in session_ids {
                    parse_id(id)?;
                }
            }
            Self::Input { text, .. }
                if text.is_empty() || text.len() > crate::terminal::TERMINAL_INPUT_MAX_BYTES =>
            {
                return Err(Error::Invalid(
                    "Input must contain 1 byte to 1 MiB.".to_owned(),
                ));
            }
            Self::CanvasAttach { path, .. } if !std::path::Path::new(path).is_absolute() => {
                return Err(Error::Invalid(
                    "Name the file by its absolute path.".to_owned(),
                ));
            }
            Self::Paste {
                text,
                pictures,
                files,
                ..
            } => {
                if !text.is_empty() || pictures.is_empty() && files.is_empty() {
                    writing(text, "paste", crate::terminal::MOST_PASTED_TEXT)?;
                }
                if pictures.len() > crate::terminal::MOST_PASTED_FILES
                    || pictures.len() + files.len() > crate::terminal::MOST_PASTED_PATHS
                    || pictures
                        .iter()
                        .chain(files)
                        .any(|file| !std::path::Path::new(file).is_absolute())
                {
                    return Err(Error::Invalid("Invalid file list for a paste.".into()));
                }
            }
            Self::Message { text, .. }
                if text.trim().is_empty() || text.len() > MESSAGE_MAX_BYTES =>
            {
                return Err(Error::Invalid(format!(
                    "A message has 1 to {MESSAGE_MAX_BYTES} bytes. Put longer text in a file and name the file."
                )));
            }
            Self::Message {
                from_session_id,
                agent,
                ..
            } => {
                if let Some(from) = from_session_id {
                    parse_id(from)?;
                }
                if let Some(agent) = agent {
                    text(agent, "agent", 64)?;
                }
            }
            Self::ChangeAgent {
                expected_runtime_incarnation_id,
                change,
                ..
            } => {
                parse_id(expected_runtime_incarnation_id)?;
                if change.is_empty() || !change.is_valid() {
                    return Err(Error::Invalid(
                        "Change the model, effort, context window, fast mode, permissions or output of the agent."
                            .to_owned(),
                    ));
                }
            }
            Self::AddAgentAccount { name, .. } => text(name, "name", 64)?,
            Self::ChooseAgent {
                change: AgentChoiceChange::Pick(pick),
                ..
            }
            | Self::DosiConfigure {
                change: AgentChoiceChange::Pick(pick),
                ..
            } => {
                for value in [&pick.account, &pick.model, &pick.effort, &pick.context]
                    .into_iter()
                    .flatten()
                {
                    text(value, "choice", 128)?;
                }
            }
            _ => {}
        }
        self.validate_resource_ids()?;
        self.validate_provider()?;
        self.validate_dosi()?;
        self.validate_meeting()?;
        self.validate_canvas()?;
        match self {
            Self::RevokeDevice { device_id, .. }
            | Self::Wake { device_id, .. }
            | Self::TestWake { device_id, .. } => text(device_id, "deviceId", 1024)?,
            Self::SignalWake { sleeper, .. } => sleeper.validate()?,
            Self::RecordWakeTest { hardware, .. } => {
                crate::wake::hardware(hardware)
                    .map(drop)
                    .ok_or_else(|| Error::Invalid("a hardware address is not valid".to_owned()))?;
            }
            Self::RegisterPush {
                platform,
                token,
                environment,
                ..
            } => push_token(*platform, token, *environment)?,
            Self::CancelReset { reset_id: id, .. }
            | Self::AnswerSharing {
                approval_id: id, ..
            } => {
                parse_id(id).map(drop)?;
            }
            Self::FinishLogin { url, .. } => text(url, "url", 8192)?,
            Self::SpeechSave { key, voice, .. } => {
                if let Some(key) = key {
                    text(&key.0, "key", 1024)?;
                }
                text(voice, "voice", 80)?;
            }
            Self::SpeechOpen { stream, source, .. } => {
                parse_id(stream)?;
                match source {
                    crate::speech::Source::Read {
                        text: words,
                        language,
                    } => {
                        if words.trim().is_empty()
                            || words.len() > 256 * 1024
                            || words.contains('\0')
                        {
                            return Err(Error::Invalid("Invalid speech text.".into()));
                        }
                        text(language, "language", 64)?;
                    }
                    crate::speech::Source::Meeting { call, .. } => {
                        parse_id(call)?;
                    }
                    crate::speech::Source::Dictation { .. } => {}
                }
            }
            Self::SpeechFeed { stream, feed, .. } => {
                parse_id(stream)?;
                if let crate::speech::Feed::Audio { data } = feed {
                    text(data, "audio", 44_000)?;
                }
            }
            Self::NotesSend { frame, .. } if frame.len() > notes::MOST_FRAME_BYTES => {
                return Err(Error::Invalid(
                    "The message for the notes is too long.".to_owned(),
                ));
            }
            Self::CheckDevice { code, .. }
            | Self::ApproveDevice { code, .. }
            | Self::LinkDevice {
                code: Some(code), ..
            } => text(code, "code", DEVICE_CODE_BYTES)?,
            Self::Befriend { username, .. } if parse_invite(username).is_some() => {}
            Self::Befriend { username, .. }
            | Self::AcceptFriend { username, .. }
            | Self::RejectFriend { username, .. }
            | Self::CancelFriend { username, .. }
            | Self::RemoveFriend { username, .. }
            | Self::BlockFriend { username, .. }
            | Self::UnblockFriend { username, .. }
            | Self::ReportFriend { username, .. }
            | Self::TrustFriend { username, .. }
            | Self::VerifyFriend { username, .. } => {
                let username = username.trim();
                if !(3..=64).contains(&username.len())
                    || !username
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
                {
                    return Err(Error::Refused(text!(
                        "A user name has 3 to 64 letters, digits, hyphens or underscores."
                    )));
                }
                if let Self::VerifyFriend { invite, .. } = self
                    && parse_invite(invite).is_none()
                {
                    return Err(Error::Invalid(
                        "invite must be the invite text of a friend".to_owned(),
                    ));
                }
                if let Self::ReportFriend { note, .. } = self
                    && !note.is_empty()
                {
                    writing(note, "note", REPORT_NOTE_BYTES)?;
                }
            }
            Self::CreateSession {
                working_dir,
                project_id,
                resume,
                branch,
                worktrees,
                command,
                agent,
                prompt,
                like,
                size,
                ..
            } => {
                for id in project_id.iter().chain(like) {
                    parse_id(id)?;
                }
                if let Some(size) = size {
                    size.geometry()?;
                }
                if let Some(command) = command {
                    text(command, "command", 1024)?;
                    text(command.trim(), "command", 1024)?;
                }
                if let Some(agent) = agent {
                    agent_start(agent)?;
                }
                if let Some(prompt) = prompt {
                    if command.is_none() && agent.is_none() {
                        return Err(Error::Invalid(
                            "A prompt needs an agent or a command.".to_owned(),
                        ));
                    }
                    writing(prompt, "prompt", 4096)?;
                }
                if let Some(directory) = working_dir {
                    directory_input(directory)?;
                }
                if let Some(directory) = worktrees {
                    directory_input(directory)?;
                }
                if let Some(branch) = branch {
                    crate::worktree::check_branch_text(branch)?;
                    if working_dir.is_none() {
                        return Err(Error::Invalid(
                            "A new branch needs the folder of its repository.".to_owned(),
                        ));
                    }
                }
                if let Some(resume) = resume {
                    parse_id(&resume.native_conversation_id)?;
                    if working_dir.is_none() {
                        return Err(Error::Invalid("resume requires workingDir".to_owned()));
                    }
                }
            }
            Self::AttachSession {
                expected_project_id,
                expected_user_ids,
                ..
            } => {
                if let Some(project) = expected_project_id {
                    parse_id(project)?;
                }
                validate_participants(expected_user_ids)?;
            }
            Self::ShareSession {
                user_ids,
                expected_user_ids,
                ..
            } => {
                validate_participants(user_ids)?;
                if let Some(expected) = expected_user_ids {
                    validate_participants(expected)?;
                }
            }
            Self::Resize { identity, .. } => identity.validate()?,
            Self::Focus {
                client_id,
                subscription_generation,
                ..
            }
            | Self::Blur {
                client_id,
                subscription_generation,
                ..
            } => {
                parse_id(client_id)?;
                if *subscription_generation == 0 {
                    return Err(Error::Invalid(
                        "subscriptionGeneration must be nonzero".to_owned(),
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl ResizeIdentity {
    fn validate(&self) -> Result<()> {
        parse_id(&self.request_id)?;
        parse_id(&self.expected_runtime_incarnation_id)?;
        parse_id(&self.subscription_id)?;
        if self.subscription_generation == 0 || self.surface_generation == 0 {
            return Err(Error::Invalid(
                "terminal generations must be nonzero".to_owned(),
            ));
        }
        self.geometry().map(|_| ())
    }

    pub(crate) fn geometry(
        &self,
    ) -> Result<(
        crate::terminal::TerminalSize,
        crate::terminal::TerminalPixelGeometry,
    )> {
        let size = crate::terminal::TerminalSize::new(self.rows, self.cols)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        let geometry = crate::terminal::TerminalPixelGeometry::new(
            self.width_pixels,
            self.height_pixels,
            self.cell_width_pixels,
            self.cell_height_pixels,
        )
        .and_then(|geometry| geometry.validate_for_size(size))
        .map_err(|error| Error::Invalid(error.to_string()))?;
        Ok((size, geometry))
    }
}

impl StartSize {
    pub(crate) fn geometry(
        self,
    ) -> Result<(crate::terminal::TerminalSize, crate::terminal::CellPixels)> {
        let size = crate::terminal::TerminalSize::new(self.rows, self.cols)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        let cell = crate::terminal::CellPixels {
            width: self.cell_width_pixels,
            height: self.cell_height_pixels,
        };
        Ok((size, cell))
    }
}

fn bound(value: Option<usize>, maximum: usize, label: &str) -> Result<()> {
    if value.is_some_and(|value| value == 0 || value > maximum) {
        return Err(Error::Invalid(format!(
            "{label} must be between 1 and {maximum}"
        )));
    }
    Ok(())
}

pub(super) fn text(value: &str, label: &str, maximum: usize) -> Result<()> {
    if value.is_empty() || value.len() > maximum || value.chars().any(char::is_control) {
        return Err(Error::Invalid(format!(
            "{label} must contain 1 to {maximum} bytes without control characters"
        )));
    }
    Ok(())
}

fn message_files(pictures: &[String], files: &[String]) -> Result<()> {
    if pictures.len() + files.len() > crate::terminal::MOST_MESSAGE_FILES {
        return Err(Error::Text(crate::terminal::too_many_files()));
    }
    if pictures
        .iter()
        .chain(files)
        .any(|file| !std::path::Path::new(file).is_absolute())
    {
        return Err(Error::Invalid(
            "Name the file by its absolute path.".to_owned(),
        ));
    }
    Ok(())
}

fn writing(value: &str, label: &str, maximum: usize) -> Result<()> {
    if value.trim().is_empty()
        || value.len() > maximum
        || value
            .chars()
            .any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
    {
        return Err(Error::Invalid(format!(
            "{label} must contain 1 to {maximum} bytes of text"
        )));
    }
    Ok(())
}

fn push_token(
    platform: PushPlatform,
    token: &str,
    environment: Option<PushEnvironment>,
) -> Result<()> {
    let refusal = match (platform, environment) {
        (PushPlatform::Apns, None) => {
            "An APNs token needs the environment development or production."
        }
        (PushPlatform::Apns, Some(_))
            if !(64..=200).contains(&token.len())
                || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
        {
            "An APNs token has 64 to 200 hexadecimal digits."
        }
        (PushPlatform::Fcm, Some(_)) => "An FCM token has no environment.",
        (PushPlatform::Fcm, None)
            if !(1..=4096).contains(&token.len())
                || !token.bytes().all(|byte| matches!(byte, b' '..=b'~')) =>
        {
            "An FCM token has 1 to 4096 printable ASCII characters."
        }
        _ => return Ok(()),
    };
    Err(Error::Invalid(refusal.to_owned()))
}

fn agent_start(start: &AgentStart) -> Result<()> {
    if let Some(account) = &start.account {
        text(account, "account", 128)?;
    }
    for value in [&start.model, &start.effort, &start.context]
        .into_iter()
        .flatten()
    {
        if !value.is_empty() {
            text(value, "choice", 128)?;
        }
    }
    Ok(())
}

const MAX_LISTEN_WORDS: usize = 400;
const MAX_LISTEN_WORD_BYTES: usize = 400;
pub(crate) const MAX_LISTEN_TIME: u32 = 24 * 60 * 60 * 1000;

fn check_source(source: &str) -> Result<()> {
    text(source, "source", 200)?;
    if source.trim().is_empty() || source.chars().any(char::is_control) {
        return Err(Error::Invalid("Name a meeting source.".to_owned()));
    }
    Ok(())
}

pub(crate) fn directory_input(value: &str) -> Result<()> {
    absolute_input(value, "working directory")
}

fn absolute_input(value: &str, label: &str) -> Result<()> {
    text(value, label, 4096)?;
    let bytes = value.as_bytes();
    let absolute = value.starts_with('/')
        || value.starts_with(r"\\")
        || (bytes.len() > 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'));
    if !absolute || value.split(['/', '\\']).any(|part| part == "..") {
        return Err(Error::Invalid(format!(
            "{label} must be absolute without parent traversal"
        )));
    }
    Ok(())
}
