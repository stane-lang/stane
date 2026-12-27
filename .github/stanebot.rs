//! Standalone GitHub Actions helper. Only the issue commenter can act for themselves.
use std::env;
use std::process::Command;

// Read after entering the per-issue queue. A PR that closes the issue reserves
// it for its author even before that person has commented on the issue.
const QUERY: &str = r#"query($owner:String!, $repo:String!, $number:Int!) {
  repository(owner:$owner, name:$repo) {
    issue(number:$number) {
      state locked
      labels(first:100) { nodes { name } }
      assignees(first:10) { nodes { login } }
      closedByPullRequestsReferences(first:1) {
        totalCount nodes { author { login } }
      }
    }
  }
}"#;

// gh handles JSON. Only fixed tokens and GitHub logins cross this interface.
const PROJECT: &str = r#".data.repository.issue |
  if . == null then error("Issue unavailable")
  elif .state != "OPEN" or .locked != false or
       (any(.labels.nodes[]; .name == "good first issue") | not) then "inactive"
  else "open", (.assignees.nodes[] | "owner " + .login),
    (.closedByPullRequestsReferences |
      if .totalCount == 0 then empty
      elif .totalCount == 1 then "pr " + (.nodes[0].author.login // "-")
      else "pr -" end)
  end"#;

#[derive(Debug, PartialEq)]
enum Action {
    Ignore,
    Claim,
    Release,
    Unchanged,
    Refuse,
}

fn decide(command: &str, author: &str, snapshot: &str) -> Action {
    let mut lines = snapshot.lines();
    if lines.next() != Some("open") {
        return Action::Ignore;
    }
    let mut assigned = false;
    let mut mine = false;
    let mut reserved = false;
    for line in lines {
        if let Some(owner) = line.strip_prefix("owner ") {
            assigned = true;
            mine |= owner.eq_ignore_ascii_case(author);
        } else if let Some(owner) = line.strip_prefix("pr ") {
            reserved |= !owner.eq_ignore_ascii_case(author);
        } else {
            return Action::Ignore;
        }
    }

    match command {
        "@stanebot claim" if mine => Action::Unchanged,
        "@stanebot claim" if assigned || reserved => Action::Refuse,
        "@stanebot claim" => Action::Claim,
        "@stanebot unclaim" if mine => Action::Release,
        "@stanebot unclaim" => Action::Refuse,
        _ => Action::Ignore,
    }
}

fn api(args: &[&str]) -> Result<String, String> {
    let out = Command::new("gh")
        .arg("api")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("GitHub API call failed ({})", out.status));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

fn main() -> Result<(), String> {
    let var = |key: &str| env::var(key).map_err(|_| format!("Missing {key}"));
    let repo = var("GITHUB_REPOSITORY")?;
    let number = var("ISSUE")?.parse::<u64>().map_err(|_| "Invalid issue")?;
    let comment = var("COMMENT")?.parse::<u64>().map_err(|_| "Invalid comment")?;
    let author = var("AUTHOR")?;
    let command = var("COMMAND")?;
    handle(api, &repo, number, comment, &author, &command)
}

fn handle(
    mut api: impl FnMut(&[&str]) -> Result<String, String>,
    repo: &str,
    number: u64,
    comment: u64,
    author: &str,
    command: &str,
) -> Result<(), String> {
    let (owner, name) = repo.split_once('/').ok_or("Missing repository owner")?;
    let path = format!("repos/{repo}/issues");
    let snapshot = api(&[
        "graphql",
        "-f",
        &format!("query={QUERY}"),
        "-f",
        &format!("owner={owner}"),
        "-f",
        &format!("repo={name}"),
        "-F",
        &format!("number={number}"),
        "--jq",
        PROJECT,
    ])?;

    let action = decide(command, author, &snapshot);
    let (method, reply) = match action {
        Action::Ignore => return Ok(()),
        Action::Unchanged | Action::Refuse => {
            let reaction = if action == Action::Unchanged {
                "+1"
            } else {
                "confused"
            };
            api(&[
                "--method",
                "POST",
                &format!("{path}/comments/{comment}/reactions"),
                "-f",
                &format!("content={reaction}"),
                "--silent",
            ])?;
            return Ok(());
        }
        Action::Claim => ("POST", format!(
            "Welcome to Stane, @{author}! You're assigned. See the [contribution guide](https://github.com/{repo}/blob/main/CONTRIBUTING.md). Comment `@stanebot unclaim` if you need to step away."
        )),
        Action::Release => ("DELETE", format!("Thanks, @{author}. I've removed your assignment.")),
    };

    // Add or remove just the caller. Never overwrite a maintainer's other assignments.
    let owners = api(&[
        "--method",
        method,
        &format!("{path}/{number}/assignees"),
        "-f",
        &format!("assignees[]={author}"),
        "--jq",
        ".assignees[].login",
    ])?;
    if owners.lines().any(|s| s.eq_ignore_ascii_case(author)) != (action == Action::Claim) {
        return Err("GitHub did not confirm the assignment change".into());
    }
    api(&[
        "--method",
        "POST",
        &format!("{path}/{number}/comments"),
        "-f",
        &format!("body={reply}"),
        "--silent",
    ])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{decide, handle, Action::*};

    const CLAIM: &str = "@stanebot claim";
    const RELEASE: &str = "@stanebot unclaim";

    #[test]
    fn only_exact_commands_on_eligible_issues() {
        for command in [
            "@Stanebot claim",
            "@stanebot claim bob",
            "> @stanebot claim",
            "@stanebot claim\nmore",
        ] {
            assert_eq!(decide(command, "ada", "open"), Ignore);
        }
        for state in ["", "inactive", "open\nunexpected"] {
            assert_eq!(decide(CLAIM, "ada", state), Ignore);
            assert_eq!(decide(RELEASE, "ada", state), Ignore);
        }
    }

    #[test]
    fn a_second_claim_cannot_displace_the_first() {
        assert_eq!(decide(CLAIM, "ada", "open\n"), Claim);
        assert_eq!(decide(CLAIM, "Ada", "open\nowner ada\n"), Unchanged);
        assert_eq!(decide(CLAIM, "bob", "open\nowner ada\n"), Refuse);
    }

    #[test]
    fn only_the_owner_can_release_their_assignment() {
        assert_eq!(decide(RELEASE, "bob", "open"), Refuse);
        assert_eq!(decide(RELEASE, "bob", "open\nowner ada"), Refuse);
        assert_eq!(decide(RELEASE, "ada", "open\nowner bob\nowner Ada\npr ada"), Release);
    }

    #[test]
    fn a_linked_pull_request_reserves_an_unassigned_issue() {
        assert_eq!(decide(CLAIM, "ada", "open\npr Ada"), Claim);
        assert_eq!(decide(CLAIM, "bob", "open\npr ada"), Refuse);
        assert_eq!(decide(CLAIM, "bob", "open\npr -"), Refuse);
        assert_eq!(decide(CLAIM, "ada", "open\nowner bob\npr ada"), Refuse);
    }

    #[test]
    fn target_only_the_commenter_and_confirm_before_replying() {
        for (command, state, method, after) in [
            (CLAIM, "open", "POST", "ada\n"),
            (RELEASE, "open\nowner ada\nowner bob", "DELETE", "bob\n"),
        ] {
            let mut calls = 0;
            let fake = |args: &[&str]| {
                calls += 1;
                match calls {
                    1 => {
                        assert_eq!(args[0], "graphql");
                        Ok(state.to_owned())
                    }
                    2 => {
                        assert_eq!(args[1], method);
                        assert_eq!(args[2], "repos/test/repo/issues/7/assignees");
                        assert_eq!(args[4], "assignees[]=ada");
                        Ok(after.to_owned())
                    }
                    3 => {
                        assert_eq!(args[2], "repos/test/repo/issues/7/comments");
                        Ok(String::new())
                    }
                    _ => panic!("unexpected request"),
                }
            };
            handle(fake, "test/repo", 7, 8, "ada", command).unwrap();
            assert_eq!(calls, 3);
        }
    }

    #[test]
    fn never_announce_an_ignored_assignment() {
        let fake = |args: &[&str]| match args[0] {
            "graphql" => Ok("open".to_owned()),
            _ if args[2].ends_with("/assignees") => Ok(String::new()),
            _ => panic!("unexpected reply"),
        };
        assert!(handle(fake, "test/repo", 7, 8, "ada", CLAIM).is_err());
    }

    #[test]
    fn a_taken_issue_only_gets_a_reaction() {
        let fake = |args: &[&str]| match args[0] {
            "graphql" => Ok("open\nowner bob".to_owned()),
            _ => {
                assert_eq!(args[2], "repos/test/repo/issues/comments/8/reactions");
                assert_eq!(args[4], "content=confused");
                Ok(String::new())
            }
        };
        handle(fake, "test/repo", 7, 8, "ada", CLAIM).unwrap();
    }
}
