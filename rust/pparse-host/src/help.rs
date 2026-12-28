//! What `pparse help` prints: spec/help.txt, a page for each command.

const PAGES: &str = include_str!("../../../spec/help.txt");
const MARK: &str = "=== ";

/// The pages: name and text.
fn pages() -> impl Iterator<Item = (&'static str, &'static str)> {
    PAGES.split(MARK).filter_map(|p| p.split_once('\n')).map(|(name, text)| (name, text.trim_end()))
}

/// The page of a command, or the first one.
pub fn page(command: Option<&str>) -> Result<&'static str, String> {
    let name = command.unwrap_or("pparse");
    if name == "hunt" && !cfg!(feature = "hunt") {
        return Err(super::NO_HUNT.into());
    }
    pages().find(|(n, _)| *n == name).map(|(_, text)| text).ok_or_else(|| {
        let names: Vec<_> = pages().skip(1).map(|(n, _)| n).collect();
        format!("no help about {name}; there is help about {}", names.join(", "))
    })
}

/// What an error about the use of a command ends with.
pub fn hint(command: Option<&str>) -> String {
    match command.filter(|c| pages().any(|(n, _)| n == *c)) {
        Some(c) => format!("see: pparse help {c}"),
        None => "see: pparse help".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_fits_a_terminal() {
        for (n, line) in PAGES.lines().enumerate() {
            assert!(line.len() < 80 && line.is_ascii() && line.trim_end() == line, "spec/help.txt:{}: {line}", n + 1);
        }
    }

    #[test]
    fn every_command_and_option_is_there() {
        let source = include_str!("lib.rs");
        let between = |from: &str, to: &str| source.split_once(from).unwrap().1.split_once(to).unwrap().0;
        let arms = |text: &'static str| text.lines().filter_map(|l| l.trim().split_once(" =>")).filter(|(l, _)| l.starts_with('"')).flat_map(|(l, _)| l.split('"').skip(1).step_by(2));
        for command in arms(between("match command.as_str() {", "other =>")) {
            assert!(pages().any(|(n, _)| n == command), "{command}");
            assert!(page(None).unwrap().contains(&format!("\n  {command} ")), "{command}");
        }
        let options: Vec<_> = arms(between("match a.as_str() {", "s if s.starts_with")).filter(|o| o.starts_with("--") && *o != "--help").collect();
        assert!(options.len() > 40);
        for option in options.into_iter().filter(|o| *o != "--version") {
            assert!(PAGES.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).any(|w| w == option), "{option}");
        }
    }
}
