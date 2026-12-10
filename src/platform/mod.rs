use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    Linux,
}

pub fn open_url_command(url: &str, os: Os) -> Result<Vec<String>, String> {
    let parsed = url::Url::parse(url).map_err(|_| "Only HTTP(S) URLs can be opened".to_owned())?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err("Only HTTP(S) URLs can be opened".to_owned());
    }
    let target = parsed.to_string();
    Ok(match os {
        Os::Windows => vec![
            "rundll32".to_owned(),
            "url.dll,FileProtocolHandler".to_owned(),
            target,
        ],
        Os::MacOs => vec!["open".to_owned(), target],
        Os::Linux => vec!["xdg-open".to_owned(), target],
    })
}

pub fn current_os() -> Os {
    if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::MacOs
    } else {
        Os::Linux
    }
}

pub fn open_external_url(url: &str) -> Result<(), String> {
    let command = open_url_command(url, current_os())?;
    let status = Command::new(&command[0])
        .args(&command[1..])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|_| "The system browser could not be opened".to_owned())?;
    if status.success() {
        Ok(())
    } else {
        Err("The system browser could not be opened".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_commands_are_platform_specific_and_reject_other_schemes() {
        assert_eq!(
            open_url_command("https://example.com/a b", Os::Linux).unwrap(),
            vec![
                "xdg-open".to_owned(),
                "https://example.com/a%20b".to_owned()
            ]
        );
        assert!(open_url_command("file:///tmp/x", Os::Linux).is_err());
        assert_eq!(
            open_url_command("http://127.0.0.1/callback", Os::MacOs).unwrap()[0],
            "open"
        );
    }
}
