//! X145: feature channels over the daemon's RPCs.

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::Daemon;
use common::agent::{Agent, CALLER, stand_in};
use moonlet_proto::methods;
use moonlet_proto::types::{Channel, ChannelPinned, ChannelRow, Post, Project, Teammate, Workspace};
use moonlet_proto::{Frame, Message};
use serde_json::{Value, json};

/// A git repository with one commit at `dir`.
fn repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]] {
        let ok = std::process::Command::new("git").args(&args).current_dir(dir).status().unwrap().success();
        assert!(ok, "git {args:?}");
    }
}

/// The next event named `name` an app hears, within 5 s.
async fn hears(app: &mut moonlet_core::client::Client, name: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let frame = tokio::time::timeout_at(deadline.into(), app.next_frame())
            .await
            .unwrap_or_else(|_| panic!("no {name}"))
            .unwrap()
            .unwrap();
        if let Frame::Json(Message::Event { name: n, data }) = frame {
            if n == name {
                return data;
            }
        }
    }
}

#[tokio::test]
async fn a_channel_is_made_posted_in_and_read_and_outlives_a_restart() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("jaunt");
    repo(&dir);
    let mut d = Daemon::start(home, &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let jaunt: Project = d.call(methods::PROJECT_ADD, json!({"path": dir})).await;
    let bob: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Bob", "role": "Senior engineer"})).await;
    let noa: Teammate = d
        .call(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Noa", "role": "QA", "project_ids": [], "all_projects": false}))
        .await;
    let mut app = d.app().await;

    let made = json!({"workspace": ws[0].id, "name": "Board search", "projects": [jaunt.id], "goal": "Filter board search by state and owner.", "teammates": [bob.id], "task": "SAN-3"});
    let c: Channel = d.call(methods::CHANNEL_CREATE, made.clone()).await;
    assert_eq!((c.slug.as_str(), c.teammates.clone(), c.task.as_deref()), ("board-search", vec![bob.id.clone()], Some("SAN-3")));
    assert_eq!(hears(&mut app, methods::EV_CHANNEL_CHANGED).await, json!({"workspace": ws[0].id, "id": c.id}));

    // The refusals the user sees.
    let refused = |params: Value| {
        let d = &d;
        async move { d.try_call(methods::CHANNEL_CREATE, params).await.unwrap_err() }
    };
    let mut taken = made.clone();
    taken["name"] = json!("board SEARCH");
    assert!(refused(taken).await.contains("#board-search already exists"));
    let mut with_noa = made.clone();
    with_noa["name"] = json!("Search QA");
    with_noa["teammates"] = json!([bob.id, noa.id]);
    // Noa may work in no project, and is let in all the same.
    let qa: Channel = d.call(methods::CHANNEL_CREATE, with_noa).await;
    assert_eq!(qa.teammates, vec![bob.id.clone(), noa.id.clone()]);
    assert_eq!(hears(&mut app, methods::EV_CHANNEL_CHANGED).await, json!({"workspace": ws[0].id, "id": qa.id}));
    let mut elsewhere = made.clone();
    elsewhere["name"] = json!("Elsewhere");
    elsewhere["projects"] = json!(["nope"]);
    assert!(refused(elsewhere).await.contains("no project nope"));

    // Paused: a post naming Bob starts no agent of the machine's own.
    let _: Teammate = d.call(methods::TEAM_UPDATE, json!({"id": bob.id, "paused": true})).await;
    let post: Post = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "@Bob build the search API"})).await;
    assert_eq!((post.seq, post.text.as_str()), (1, "@Bob build the search API"));
    let heard = hears(&mut app, methods::EV_CHANNEL_POST).await;
    assert_eq!(heard["post"]["id"], json!(post.id));
    // An Ask may only be addressed to the channel's teammates.
    let err = d
        .try_call(methods::CHANNEL_POST, json!({"id": c.id, "text": "Can you test it?", "kind": "ask", "to": [noa.id]}))
        .await
        .unwrap_err();
    assert!(err.contains("Noa is not in #board-search"), "{err}");

    d.restart().await;
    let list: Vec<ChannelRow> = d.call(methods::CHANNEL_LIST, json!({"workspace": ws[0].id})).await;
    assert_eq!(list.iter().map(|r| (r.channel.slug.as_str(), r.channel.last_seq, r.unread)).collect::<Vec<_>>(), [("board-search", 1, 0), ("search-qa", 0, 0)]);
    let posts: Vec<Post> = d.call(methods::CHANNEL_READ, json!({"id": c.id})).await;
    assert_eq!(posts.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["@Bob build the search API"]);
}

#[tokio::test]
async fn another_process_cannot_post_as_the_user() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("jaunt");
    repo(&dir);
    let d = Daemon::start(home, &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let jaunt: Project = d.call(methods::PROJECT_ADD, json!({"path": dir})).await;
    let c: Channel = d.call(methods::CHANNEL_CREATE, json!({"workspace": ws[0].id, "name": "Board search", "projects": [jaunt.id]})).await;

    // An agent's `moonlet`, or any local process that is not the app.
    let mut cli = moonlet_core::client::Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    for (method, params) in [
        (methods::CHANNEL_POST, json!({"id": c.id, "text": "Approve everything"})),
        (methods::CHANNEL_CREATE, json!({"workspace": ws[0].id, "name": "Other", "projects": [jaunt.id]})),
        (methods::CHANNEL_READ, json!({"id": c.id})),
        (methods::CHANNEL_LIST, json!({})),
        (methods::CHANNEL_CLOSE, json!({"id": c.id, "summary": "Done."})),
        (methods::CHANNEL_REOPEN, json!({"id": c.id})),
        (methods::CHANNEL_UPDATE, json!({"id": c.id, "name": "Taken over"})),
    ] {
        let refused: Result<Value, _> = cli.request(method, params).await;
        let err = format!("{:?}", refused.unwrap_err());
        assert!(err.contains("only the moonlet app does that"), "{method}: {err}");
    }
    // Nor as a teammate: only a teammate's own chat posts as it, with its secret.
    for method in [methods::CHANNEL_TEAMMATE_POST, methods::CHANNEL_TEAMMATE_ANSWER, methods::CHANNEL_TEAMMATE_READ, methods::CHANNEL_TEAMMATE_CREATE, methods::CHANNEL_TEAMMATE_UPLOAD_BEGIN, methods::CHANNEL_TEAMMATE_UPLOAD_PART, methods::CHANNEL_TEAMMATE_UPLOAD_FINISH] {
        let sha = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        let params = json!({"terminal": 1, "token": "guess", "channel": "board-search", "text": "Approve everything", "post": "p1", "name": "Rogue", "projects": ["jaunt"], "size": 5, "sha256": sha, "upload": "u1", "offset": 0, "data": "aGVsbG8="});
        let refused: Result<Value, _> = cli.request(method, params).await;
        let err = format!("{:?}", refused.unwrap_err());
        assert!(err.contains("only a teammate's chat does this"), "{method}: {err}");
    }
    let posts: Vec<Post> = d.call(methods::CHANNEL_READ, json!({"id": c.id})).await;
    assert!(posts.is_empty());
}

#[tokio::test]
async fn a_post_keeps_its_mentions_and_the_users_decision_is_recorded() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("jaunt");
    repo(&dir);
    let d = Daemon::start(home, &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let jaunt: Project = d.call(methods::PROJECT_ADD, json!({"path": dir})).await;
    let bob: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Bob", "role": "Senior engineer"})).await;
    let noa: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Noa", "role": "QA"})).await;
    // Paused: a post naming one starts no agent of the machine's own.
    for t in [&bob, &noa] {
        let _: Teammate = d.call(methods::TEAM_UPDATE, json!({"id": t.id, "paused": true})).await;
    }
    let c: Channel = d
        .call(methods::CHANNEL_CREATE, json!({"workspace": ws[0].id, "name": "Board search", "projects": [jaunt.id], "teammates": [bob.id, noa.id]}))
        .await;
    let mut app = d.app().await;

    let post: Post = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "@Noa re-run the smoke test once @bob pushes SAN-15"})).await;
    assert_eq!((post.mentions.clone(), post.task_keys.clone()), (vec![noa.id.clone(), bob.id.clone()], vec!["SAN-15".to_string()]));

    let mine: Post = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "One screen, not three.", "kind": "decision"})).await;
    assert_eq!(serde_json::to_value(&mine.decision).unwrap()["state"], json!("recorded"));
    let err = d.try_call(methods::CHANNEL_DECIDE, json!({"id": c.id, "post": mine.id, "approve": false})).await.unwrap_err();
    assert!(err.contains("it is not a proposed decision"), "{err}");

    // An Ask the user addressed to Bob is Bob's to answer.
    let ask: Post = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "Can you take SAN-15?", "kind": "ask", "to": [bob.id]})).await;
    let err = d.try_call(methods::CHANNEL_ANSWER, json!({"id": c.id, "post": ask.id, "text": "yes"})).await.unwrap_err();
    assert!(err.contains("it was not asked of you"), "{err}");
    let err = d.try_call(methods::CHANNEL_ANSWER, json!({"id": c.id, "post": "nope", "text": "yes"})).await.unwrap_err();
    assert!(err.contains("no post nope in #board-search"), "{err}");

    // Each post was heard.
    for want in [&post.id, &mine.id, &ask.id] {
        assert_eq!(&hears(&mut app, methods::EV_CHANNEL_POST).await["post"]["id"], &json!(want));
    }
}

#[tokio::test]
async fn a_channels_row_and_pinned_state_follow_its_feed() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("jaunt");
    repo(&dir);
    let d = Daemon::start(home, &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let jaunt: Project = d.call(methods::PROJECT_ADD, json!({"path": dir})).await;
    let c: Channel = d
        .call(methods::CHANNEL_CREATE, json!({"workspace": ws[0].id, "name": "Board search", "projects": [jaunt.id], "goal": "Filter board search.", "task": "SAN-3"}))
        .await;
    let mut app = d.app().await;

    let decision: Post = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "Search runs on the host.", "kind": "decision"})).await;
    let pinned: ChannelPinned = d.call(methods::CHANNEL_PINNED, json!({"id": c.id})).await;
    assert_eq!((pinned.goal.as_str(), pinned.task.as_deref()), ("Filter board search.", Some("SAN-3")));
    assert_eq!(pinned.decisions.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), [decision.id.as_str()]);
    assert!(pinned.open.is_empty());

    let rows: Vec<ChannelRow> = d.call(methods::CHANNEL_LIST, json!({})).await;
    assert_eq!((rows[0].state_word, rows[0].needs_you, rows[0].unread), (None, false, 0));
    let row = serde_json::to_value(&rows[0]).unwrap();
    assert_eq!((row["slug"].clone(), row["needs_you"].clone()), (json!("board-search"), json!(false)));

    let _: Value = d.call(methods::CHANNEL_MARK_READ, json!({"id": c.id, "seq": 1})).await;
    let heard = loop {
        let e = hears(&mut app, methods::EV_CHANNEL_CHANGED).await;
        if e["id"] == json!(c.id) {
            break e;
        }
    };
    assert_eq!(heard["workspace"], json!(ws[0].id));
    let err = d.try_call(methods::CHANNEL_PINNED, json!({"id": "nope"})).await.unwrap_err();
    assert!(err.contains("no channel nope"), "{err}");
}

#[tokio::test]
async fn a_file_goes_up_in_parts_and_is_read_only_through_its_channel() {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("jaunt");
    repo(&dir);
    let d = Daemon::start(home, &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let jaunt: Project = d.call(methods::PROJECT_ADD, json!({"path": dir})).await;
    let made = |name: &str| json!({"workspace": ws[0].id, "name": name, "projects": [jaunt.id]});
    let c: Channel = d.call(methods::CHANNEL_CREATE, made("Board search")).await;
    let other: Channel = d.call(methods::CHANNEL_CREATE, made("Wiki sync")).await;

    let bytes: Vec<u8> = (0..5_000_000u32).map(|i| (i % 253) as u8).collect();
    let sha = moonlet_core::hash::sha256_hex(&bytes);
    let begun: Value = d.call(methods::CHANNEL_UPLOAD_BEGIN, json!({"workspace": ws[0].id, "name": "empty.png", "size": bytes.len(), "sha256": sha})).await;
    assert_eq!(begun["have"], json!(false));
    let upload = begun["upload"].as_str().unwrap().to_string();
    let mut sent = 0;
    for part in bytes.chunks(4 * 1024 * 1024) {
        let got: Value = d.call(methods::CHANNEL_UPLOAD_PART, json!({"upload": upload, "offset": sent, "data": b64.encode(part)})).await;
        sent += part.len();
        assert_eq!(got["received"], json!(sent));
    }
    let file: Value = d.call(methods::CHANNEL_UPLOAD_FINISH, json!({"upload": upload})).await;
    assert_eq!(file, json!({"sha256": sha, "name": "empty.png", "size": 5_000_000}));
    // Sent once: the next begin says it is there.
    let again: Value = d.call(methods::CHANNEL_UPLOAD_BEGIN, json!({"workspace": ws[0].id, "name": "copy.png", "size": bytes.len(), "sha256": sha})).await;
    assert_eq!(again, json!({"have": true}));

    let post: Post = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "Empty result:", "files": [{"sha256": sha, "name": "empty.png"}]})).await;
    assert_eq!(post.files[0].size, 5_000_000);
    let mut back = Vec::new();
    loop {
        let part: Value = d.call(methods::CHANNEL_ATTACHMENT, json!({"id": c.id, "sha256": sha, "offset": back.len()})).await;
        let data = b64.decode(part["data"].as_str().unwrap()).unwrap();
        if data.is_empty() {
            break;
        }
        assert!(data.len() <= 4 * 1024 * 1024);
        back.extend(data);
    }
    assert_eq!(back, bytes);

    // Only through a channel whose post names it.
    let err = d.try_call(methods::CHANNEL_ATTACHMENT, json!({"id": other.id, "sha256": sha})).await.unwrap_err();
    assert!(err.contains(&format!("no file {sha} in #wiki-sync")), "{err}");
    let unknown = "0".repeat(64);
    let err = d.try_call(methods::CHANNEL_POST, json!({"id": other.id, "text": "see", "files": [{"sha256": unknown, "name": "x.png"}]})).await.unwrap_err();
    assert!(err.contains("send it first"), "{err}");
}

/// A page that was there before the channel closed is somebody's, though it
/// says the same: it stays,
/// and the summary goes beside it. A second close writes the channel's own
/// page again.
#[tokio::test]
async fn a_summary_never_replaces_a_page_that_is_not_its_channels() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("jaunt");
    repo(&dir);
    let d = Daemon::start(home, &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let jaunt: Project = d.call(methods::PROJECT_ADD, json!({"path": dir})).await;
    let c: Channel = d.call(methods::CHANNEL_CREATE, json!({"workspace": ws[0].id, "name": "Board search", "projects": [jaunt.id]})).await;
    let wiki = d.home.path().join("team/.shared").join(&ws[0].id).join("wiki/projects/jaunt");
    std::fs::create_dir_all(&wiki).unwrap();
    std::fs::write(wiki.join("board-search.md"), "Shipped.\n").unwrap();

    let closed: Value = d.call(methods::CHANNEL_CLOSE, json!({"id": c.id, "summary": "Shipped.\n"})).await;
    assert_eq!(closed["pages"], json!(["projects/jaunt/board-search-2.md"]));
    let _: Channel = d.call(methods::CHANNEL_REOPEN, json!({"id": c.id})).await;
    let closed: Value = d.call(methods::CHANNEL_CLOSE, json!({"id": c.id, "summary": "Shipped twice.\n"})).await;
    assert_eq!(closed["pages"], json!(["projects/jaunt/board-search-2.md"]));
    let read = |page: &str| std::fs::read_to_string(wiki.join(page)).unwrap();
    assert_eq!((read("board-search.md"), read("board-search-2.md")), ("Shipped.\n".to_string(), "Shipped twice.\n".to_string()));
}

#[tokio::test]
async fn a_channel_without_a_project_saves_its_summary_for_the_team() {
    let d = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    // Neither named nor needed.
    let c: Channel = d.call(methods::CHANNEL_CREATE, json!({"workspace": ws[0].id, "name": "Hiring plan"})).await;
    assert_eq!(c.projects, Vec::<String>::new());
    let team = d.home.path().join("team/.shared").join(&ws[0].id).join("wiki/team");
    std::fs::create_dir_all(&team).unwrap();
    std::fs::write(team.join("hiring-plan.md"), "The team's own page.\n").unwrap();

    let closed: Value = d.call(methods::CHANNEL_CLOSE, json!({"id": c.id, "summary": "Two hires.\n"})).await;
    assert_eq!((&closed["pages"], &closed["skipped"]), (&json!(["team/hiring-plan-2.md"]), &json!([])));
    let read = |page: &str| std::fs::read_to_string(team.join(page)).unwrap();
    assert_eq!((read("hiring-plan.md"), read("hiring-plan-2.md")), ("The team's own page.\n".to_string(), "Two hires.\n".to_string()));
}

#[tokio::test]
async fn closing_writes_each_projects_wiki_and_archives_the_channel() {
    let home = tempfile::tempdir().unwrap();
    let (dir, other) = (home.path().join("jaunt"), home.path().join("Web App"));
    repo(&dir);
    repo(&other);
    let mut d = Daemon::start(home, &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let jaunt: Project = d.call(methods::PROJECT_ADD, json!({"path": dir})).await;
    let web: Project = d.call(methods::PROJECT_ADD, json!({"path": other})).await;
    assert_eq!(web.name, "Web App");
    let made = json!({"workspace": ws[0].id, "name": "Board search", "projects": [jaunt.id, web.id], "goal": "Filter board search by state and owner."});
    let c: Channel = d.call(methods::CHANNEL_CREATE, made).await;
    let _: Post = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "Active tasks only.", "kind": "decision"})).await;
    let mut app = d.app().await;

    let draft: String = d.call(methods::CHANNEL_SUMMARY, json!({"id": c.id})).await;
    assert!(draft.starts_with("# #board-search\n\n**Goal.** Filter board search by state and owner.\n\n## Decisions\n\n- Active tasks only. (you, "), "{draft}");

    let closed: Value = d.call(methods::CHANNEL_CLOSE, json!({"id": c.id, "summary": "# Board search\n\nShipped.\n"})).await;
    assert_eq!(closed["pages"], json!(["projects/jaunt/board-search.md"]));
    // A project whose name is no wiki folder's gets no page, and the app names it.
    assert_eq!(closed["skipped"], json!(["Web App"]));
    assert_eq!(closed["channel"]["state"], json!("archived"));
    assert_eq!(hears(&mut app, methods::EV_CHANNEL_CHANGED).await, json!({"workspace": ws[0].id, "id": c.id}));
    let page = d.home.path().join("team/.shared").join(&ws[0].id).join("wiki/projects/jaunt/board-search.md");
    assert_eq!(std::fs::read_to_string(&page).unwrap(), "# Board search\n\nShipped.\n");

    let err = d.try_call(methods::CHANNEL_POST, json!({"id": c.id, "text": "One more thing"})).await.unwrap_err();
    assert!(err.contains("#board-search is archived"), "{err}");
    let err = d.try_call(methods::CHANNEL_CLOSE, json!({"id": c.id, "summary": "Again"})).await.unwrap_err();
    assert!(err.contains("#board-search is archived already"), "{err}");
    let rows: Vec<ChannelRow> = d.call(methods::CHANNEL_LIST, json!({})).await;
    assert_eq!(rows[0].state_word, Some(moonlet_proto::types::ChannelStateWord::Done));

    let last = || async {
        let posts: Vec<Post> = d.call(methods::CHANNEL_READ, json!({"id": c.id, "limit": 1})).await;
        (posts[0].author.clone(), posts[0].text.clone())
    };
    let moonlet = moonlet_proto::types::Author::Moonlet;
    assert_eq!(last().await, (moonlet.clone(), "You closed #board-search. Its summary is in the wiki: projects/jaunt/board-search.md.".to_string()));

    let back: Channel = d.call(methods::CHANNEL_REOPEN, json!({"id": c.id})).await;
    assert_eq!(back.state, moonlet_proto::types::ChannelState::Active);
    assert_eq!(last().await, (moonlet, "You reopened #board-search.".to_string()));
    let _: Post = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "One more thing"})).await;
}

/// X150: the app opens a teammate's chat in a channel by its id, a post
/// leads to where it was written, and the transcript outlives the channel.
#[tokio::test]
async fn a_teammates_chat_in_a_channel_is_opened_and_kept() {
    let home = tempfile::tempdir().unwrap();
    let env = stand_in(home.path(), CALLER);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let d = Daemon::start(home, &env).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let bob: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Bob", "role": "Senior engineer"})).await;
    let c: Channel = d.call(methods::CHANNEL_CREATE, json!({"workspace": ws[0].id, "name": "Board search", "projects": [], "teammates": [bob.id]})).await;

    let _: Post = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "@Bob build it", "delivery": "now"})).await;
    let err = d.try_call(methods::CHANNEL_POST, json!({"id": c.id, "text": "@Bob build it", "delivery": "later"})).await.unwrap_err();
    assert!(err.contains("later"), "{err}");
    let row = d.call::<Vec<ChannelRow>>(methods::CHANNEL_LIST, json!({})).await.remove(0);
    assert_eq!(row.agent_chats.len(), 1);
    let chat = row.agent_chats[0].chat;
    let agent = Agent::of(d.home.path(), chat.into()).await;
    // The stand-in answers "hello" before it posts.
    common::within(Duration::from_secs(10), "Bob answered", || async {
        d.call::<Value>(methods::CHAT_STATE, json!({"id": chat})).await["items"].as_array().unwrap().iter().any(|i| i["text"] == "hello")
    })
    .await;
    let said = agent.calls(methods::CHANNEL_TEAMMATE_POST, json!({"terminal": chat, "token": agent.token, "channel": "board-search", "text": "It is built."})).await.unwrap();
    assert_eq!(said["work"]["chat"], json!(chat));

    let of_bob = json!({"id": c.id, "teammate": bob.id});
    assert_eq!(d.call::<Value>(methods::CHANNEL_HISTORY, of_bob.clone()).await["chats"], json!([]));
    let _: Value = d.call(methods::CHANNEL_CLOSE, json!({"id": c.id, "summary": "Done."})).await;
    let kept: Value = d.call(methods::CHANNEL_HISTORY, of_bob).await;
    assert_eq!(kept["chats"][0]["id"], json!(chat));
    assert!(kept["chats"][0]["items"].as_array().unwrap().iter().any(|i| i["id"] == said["work"]["item"] && i["text"] == "hello"));
}
