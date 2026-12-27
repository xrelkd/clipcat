use std::io::Write;

use clap::{Command, ValueEnum};

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum Shell {
    Bash,
    Elvish,
    Fish,
    #[value(name = "powershell")]
    PowerShell,
    Zsh,
    Nushell,
}

impl Shell {
    pub fn generate(self, cmd: &mut Command, bin_name: &str, buf: &mut dyn Write) {
        match self {
            Self::Bash => clap_complete::generate(clap_complete::Shell::Bash, cmd, bin_name, buf),
            Self::Elvish => {
                clap_complete::generate(clap_complete::Shell::Elvish, cmd, bin_name, buf);
            }
            Self::Fish => clap_complete::generate(clap_complete::Shell::Fish, cmd, bin_name, buf),
            Self::PowerShell => {
                clap_complete::generate(clap_complete::Shell::PowerShell, cmd, bin_name, buf);
            }
            Self::Zsh => clap_complete::generate(clap_complete::Shell::Zsh, cmd, bin_name, buf),
            Self::Nushell => {
                clap_complete::generate(clap_complete_nushell::Nushell, cmd, bin_name, buf);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::ValueEnum;

    use super::Shell;

    #[test]
    fn shell_value_names() {
        let names: Vec<String> = Shell::value_variants()
            .iter()
            .filter_map(|v| v.to_possible_value().map(|p| p.get_name().to_owned()))
            .collect();
        assert_eq!(names, vec!["bash", "elvish", "fish", "powershell", "zsh", "nushell"]);
    }

    #[test]
    fn shell_accepts_expected_names() {
        assert_eq!(Shell::from_str("bash", true), Ok(Shell::Bash));
        assert_eq!(Shell::from_str("elvish", true), Ok(Shell::Elvish));
        assert_eq!(Shell::from_str("fish", true), Ok(Shell::Fish));
        assert_eq!(Shell::from_str("powershell", true), Ok(Shell::PowerShell));
        assert_eq!(Shell::from_str("zsh", true), Ok(Shell::Zsh));
        assert_eq!(Shell::from_str("nushell", true), Ok(Shell::Nushell));
    }

    #[test]
    fn generate_nushell_script() {
        let mut cmd = clap::Command::new("clipcatctl").subcommand(clap::Command::new("list"));
        let mut buf = Vec::new();
        Shell::Nushell.generate(&mut cmd, "clipcatctl", &mut buf);
        let script = String::from_utf8(buf).expect("nushell completion should be utf-8");
        assert!(script.contains("clipcatctl"));
        assert!(script.contains("list"));
    }
}
