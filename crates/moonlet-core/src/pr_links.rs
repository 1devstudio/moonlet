//! The pull requests a session opened (X140): reading them from what a
//! Bash call printed, and which of a session's PRs is its current one.

/// A pull request named by a URL: `https://github.com/acme/shop/pull/12`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrRef {
    pub url: String,
    pub number: u64,
}

/// The PRs a Bash call created, from its `command` and what it printed.
/// `gh pr create` prints its PR's URL on stdout; `gh stack submit` lists
/// its PRs, and which stream it uses is not relied on.
pub fn created_prs(command: &str, stdout: &str, stderr: &str) -> Vec<PrRef> {
    if runs(command, &["pr", "create"]) {
        pr_urls(stdout)
    } else if runs(command, &["stack", "submit"]) {
        pr_urls(&format!("{stdout}\n{stderr}"))
    } else {
        Vec::new()
    }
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

    /// `gh stack submit` lists the PRs of the stack, whichever stream it
    /// writes them on; one is named twice, and prose around a URL is not part
    /// of it. (Its output has not been captured: the lines are the URLs'.)
    #[test]
    fn a_gh_stack_submit_names_every_pr_of_the_stack_once() {
        let err = "Pushed 3 branches\nCreated https://github.com/acme/shop/pull/21 (draft)\n";
        let out = "https://github.com/acme/shop/pull/21\nhttps://github.com/acme/shop/pull/22.\n(see https://github.com/acme/shop/pull/23)\n";
        assert_eq!(
            created_prs("cd app && gh stack submit --auto", out, err),
            [pr("acme/shop", 21), pr("acme/shop", 22), pr("acme/shop", 23)]
        );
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
