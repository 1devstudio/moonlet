//! The pull requests a session opened (X140): reading them from what a
//! Bash call printed, and which of a session's PRs is its current one.

/// A pull request named by a URL: `https://github.com/acme/shop/pull/12`,
/// or by its number alone (an empty `url`), as `gh stack submit` names one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrRef {
    pub url: String,
    pub number: u64,
}

/// The PRs a Bash call created, from its `command` and what it printed.
/// `gh pr create` prints its PR's URL on stdout; `gh stack submit` says
/// `Created PR #<n> for <branch>` for each PR it made, on either stream.
pub fn created_prs(command: &str, stdout: &str, stderr: &str) -> Vec<PrRef> {
    if runs(command, &["pr", "create"]) {
        pr_urls(stdout)
    } else if runs(command, &["stack", "submit"]) {
        let text = format!("{stdout}\n{stderr}");
        let mut found = pr_urls(&text);
        for number in created_numbers(&text) {
            if !found.iter().any(|p| p.number == number) {
                found.push(PrRef { url: String::new(), number });
            }
        }
        found
    } else {
        Vec::new()
    }
}

/// The numbers of `Created PR #<n> for <branch>` lines: how `gh stack
/// submit` names a PR it made, without a URL.
fn created_numbers(text: &str) -> Vec<u64> {
    let mut numbers = Vec::new();
    for line in text.lines() {
        let Some((_, rest)) = line.split_once("Created PR #") else { continue };
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<u64>()
            && n > 0
            && rest[digits.len()..].starts_with(" for ")
            && !numbers.contains(&n)
        {
            numbers.push(n);
        }
    }
    numbers
}

/// What a user typed to link a PR: its number (`12` or `#12`), or the URL
/// of its page, whose number and URL are both returned.
pub fn parse_pr_input(input: &str) -> Option<(u64, Option<String>)> {
    let input = input.trim();
    if let Some(digits) = input.strip_prefix('#').or(Some(input)).filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())) {
        return digits.parse().ok().filter(|n| *n > 0).map(|n| (n, None));
    }
    let input = input.trim_end_matches('/');
    match pr_urls(input).as_slice() {
        [one] if one.url == input => Some((one.number, Some(one.url.clone()))),
        _ => None,
    }
}

/// Whether one of the command's simple commands is `gh <words…>`.
fn runs(command: &str, words: &[&str]) -> bool {
    command
        .split(['\n', ';', '&', '|'])
        .any(|part| {
            let mut tokens = part.split_whitespace().skip_while(|t| t.contains('=') && !t.starts_with('-'));
            tokens.next() == Some("gh") && words.iter().all(|w| tokens.next() == Some(*w))
        })
}

/// Every `https://<host>/<owner>/<repo>/pull/<n>` in `text`, once each and
/// in order.
fn pr_urls(text: &str) -> Vec<PrRef> {
    let mut found: Vec<PrRef> = Vec::new();
    for word in text.split_whitespace() {
        let Some(rest) = word.trim_start_matches(|c| "([<\"'".contains(c)).strip_prefix("https://") else { continue };
        let parts: Vec<&str> = rest.split('/').collect();
        let [_host, owner, repo, "pull", number] = parts[..] else { continue };
        let digits: String = number.chars().take_while(char::is_ascii_digit).collect();
        let Ok(n) = digits.parse::<u64>() else { continue };
        if owner.is_empty() || repo.is_empty() || n == 0 {
            continue;
        }
        let url = format!("https://{}/{owner}/{repo}/pull/{n}", parts[0]);
        if !found.iter().any(|p| p.url == url) {
            found.push(PrRef { url, number: n });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare(number: u64) -> PrRef {
        PrRef { url: String::new(), number }
    }

    fn pr(owner_repo: &str, number: u64) -> PrRef {
        PrRef { url: format!("https://github.com/{owner_repo}/pull/{number}"), number }
    }

    /// `PostToolUse` of a Bash call, captured from Claude Code 2.1.337: its
    /// `tool_input.command` and `tool_response.stdout`.
    #[test]
    fn a_gh_pr_create_names_its_pr_by_the_url_it_prints() {
        let out = "https://github.com/acme/shop/pull/12\n";
        assert_eq!(created_prs("gh pr create --fill", out, ""), [pr("acme/shop", 12)]);
    }

    /// `gh stack submit` (v0.1.0) prints one `Created PR #<n> for <branch>`
    /// line per new PR on stderr, with no URL (captured 2026-12-06); a PR it
    /// finds up to date is not a created one. A URL it might print instead
    /// names its PR as well, once.
    #[test]
    fn a_gh_stack_submit_names_every_pr_it_created_once() {
        let err = "Checking stack state...\nPushing to origin...\n\u{2713} Created PR #804 for x140/core\n\u{2713} Created PR #805 for x140/hook\nPR #806 for x140/menu is up to date\n\u{2713} Stack created on GitHub with 3 PRs (stack #807)\n";
        assert_eq!(created_prs("gh stack submit --auto --open", "", err), [bare(804), bare(805)]);
        let out = "https://github.com/acme/shop/pull/21\nhttps://github.com/acme/shop/pull/22.\n(see https://github.com/acme/shop/pull/23)\n";
        assert_eq!(created_prs("cd app && gh stack submit --auto", out, ""), [pr("acme/shop", 21), pr("acme/shop", 22), pr("acme/shop", 23)]);
    }

    #[test]
    fn a_number_or_the_url_of_a_prs_page_names_a_pr_and_nothing_else_does() {
        assert_eq!(parse_pr_input("12"), Some((12, None)));
        assert_eq!(parse_pr_input(" #12 "), Some((12, None)));
        assert_eq!(parse_pr_input("https://github.com/acme/shop/pull/12"), Some((12, Some("https://github.com/acme/shop/pull/12".into()))));
        assert_eq!(parse_pr_input("https://github.com/acme/shop/pull/12/"), Some((12, Some("https://github.com/acme/shop/pull/12".into()))));
        for no in ["", "0", "not a pr", "https://github.com/acme/shop/issues/12", "see https://github.com/acme/shop/pull/12", "-3", "12abc"] {
            assert_eq!(parse_pr_input(no), None, "{no:?}");
        }
    }

    /// A command that only shows a PR, or merely mentions the command that
    /// creates one, creates none, whatever URL it prints.
    #[test]
    fn a_command_that_creates_no_pr_links_none() {
        let out = "https://github.com/acme/shop/pull/12\n";
        for command in [
            "gh pr view 12 --json url -q .url",
            "gh pr list --head fix-cart",
            "gh pr checks 12",
            "echo gh pr create",
            "git commit -m \"then gh pr create\"",
            "echo https://github.com/acme/shop/pull/12",
        ] {
            assert_eq!(created_prs(command, out, out), [], "{command}");
        }
        // One that creates it among others, or with its environment set.
        assert_eq!(created_prs("git push -u origin HEAD && GH_TOKEN=x gh pr create --fill", out, ""), [pr("acme/shop", 12)]);
    }
}
