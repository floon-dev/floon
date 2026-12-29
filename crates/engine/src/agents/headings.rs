//! The headings of an agent's answer, which is Markdown: what there is to
//! go to in a long one.

/// Characters kept of one.
const LENGTH: usize = 200;

/// The headings in `text`, in order, without their markup. A line all in
/// bold counts too: agents use it as one.
pub(crate) fn headings(text: &str) -> impl Iterator<Item = String> + '_ {
    let mut in_code = false;
    text.lines().filter_map(move |line| {
        let line = line.trim_end();
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            return None;
        }
        let words = if in_code { None } else { marked(line).or_else(|| bold(line)) }?;
        let plain: String = words.chars().filter(|c| !"*`".contains(*c)).take(LENGTH).collect();
        let plain = plain.trim().to_owned();
        plain.contains(char::is_alphanumeric).then_some(plain)
    })
}

/// What follows the signs of `## Like this`.
fn marked(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches('#');
    let deep = line.len() - rest.len();
    ((1..=6).contains(&deep) && rest.starts_with(' ')).then(|| rest.trim_end_matches('#'))
}

/// What is in `**Like this**`.
fn bold(line: &str) -> Option<&str> {
    let line = line.trim_end_matches(':');
    let within = line.strip_prefix("**")?.strip_suffix("**")?;
    (!within.contains("**")).then(|| within.trim_end_matches(':'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_are_found_without_their_markup() {
        let text = "Done.\n\n## What `floon` does ##\n\n**Why:**\n**Bold** at the start\n#no\n\
                    ```sh\n# a comment\n```\n### *Next*\n####### seven\n**a** and **b**\n---\n# ";
        let found: Vec<_> = headings(text).collect();
        assert_eq!(found, ["What floon does", "Why", "Next"]);
    }
}
