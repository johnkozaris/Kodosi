//! How Chromium starts.

use cef::*;

use crate::renderer;

pub(crate) fn app() -> App {
    AppBuilder::new(Switches)
}

#[derive(Clone)]
struct Switches;

wrap_app! {
    struct AppBuilder {
        switches: Switches,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefStringUtf16>,
            command_line: Option<&mut CommandLine>,
        ) {
            let (None, Some(command_line)) = (process_type, command_line) else {
                return;
            };
            // CEF must still receive WebContents audio. Chromium's null output
            // keeps it off the host's speakers, including unobserved tabs.
            command_line.append_switch(Some(&"disable-audio-output".into()));
            command_line.append_switch(Some(&"hide-crash-restore-bubble".into()));
            for (switch, value) in crate::devtools::switches() {
                match value {
                    Some(value) => command_line
                        .append_switch_with_value(Some(&switch.into()), Some(&value.into())),
                    None => command_line.append_switch(Some(&switch.into())),
                }
            }
            if cfg!(target_os = "linux") {
                command_line.append_switch_with_value(
                    Some(&"ozone-platform".into()),
                    Some(&"headless".into()),
                );
            }
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(renderer::handler())
        }
    }
}
