//! What dash asks before a link opens another program. Which links may do that is decided in the
//! engine crate, see `engine::program_scheme`.

/// What kind of program opens it, for the question.
fn kind(scheme: &str) -> String {
    match scheme {
        "mailto" => "your mail program",
        "tel" | "callto" | "sip" | "sips" => "a program for phone calls",
        "sms" | "smsto" => "a program for text messages",
        "webcal" | "webcals" => "a calendar program",
        "magnet" => "a program for torrents",
        "zoommtg" | "zoomus" | "msteams" | "ms-teams" | "skype" | "webex" | "slack" | "discord"
        | "tg" | "whatsapp" => "a program for chats and meetings",
        "steam" | "com.epicgames.launcher" | "roblox" | "roblox-player" => "a program for games",
        "spotify" | "itunes" | "itms" => "a program for music",
        "ms-word" | "ms-excel" | "ms-powerpoint" | "onenote" => "an Office program",
        "vscode" | "vscode-insiders" | "jetbrains" => "a program for writing code",
        "ms-settings" => "the settings of Windows",
        "ms-windows-store" => "the Microsoft Store",
        "microsoft-edge" => "Microsoft Edge",
        _ => return format!("another program, for “{scheme}” links"),
    }
    .into()
}

/// The question itself. `host` is empty if the engine does not say who asks.
pub fn question(host: &str, scheme: &str) -> String {
    let who = if host.is_empty() { "This page" } else { host };
    format!("{who} wants to open {}", kind(scheme))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_the_kind() {
        let ask = |scheme| question("a.example", scheme);
        assert_eq!(ask("mailto"), "a.example wants to open your mail program");
        assert_eq!(
            ask("dash-test"),
            "a.example wants to open another program, for “dash-test” links"
        );
        assert!(question("", "tel").starts_with("This page wants"));
    }
}
