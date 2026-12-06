import { describe, expect, it } from "vitest";
import { codeToCopy, fileToOpen, isMarkdownPath, linkToOpen, linkToolbarPosition, openableUrl, previewDocument, renderChatMarkdown, renderChatMarkdownAs, renderMarkdown, renderTaskMarkdown, renderUserMarkdown, renderWikiMarkdown } from "./markdown";

describe("markdown preview", () => {
  it("renders tables, code and highlights", async () => {
    const html = await renderMarkdown("# T\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n", false);
    expect(html).toContain("<table>");
    expect(html).toContain("hljs-keyword");
  });

  it("strips scripts, handlers and javascript: links", async () => {
    const html = await renderMarkdown('<script>alert(1)</script><img src=x onerror="alert(2)"><a href="javascript:alert(3)">x</a><iframe src="https://evil"></iframe>', false);
    expect(html).not.toMatch(/<script|onerror|javascript:|<iframe/);
  });

  it("shows front matter as a key/value card, not a rule and a heading", async () => {
    const src = "---\nname: qa\ndescription: Senior QA engineer\ndisallowedTools: Edit, NotebookEdit, Agent, Workflow\nmodel: inherit\neffort: high\ncolor: green\n---\n\nYou are a senior QA engineer.\n";
    const doc = new DOMParser().parseFromString(await renderMarkdown(src, false), "text/html");
    const rows = [...doc.querySelectorAll(".front-matter .fm-row")].map((r) => [r.querySelector(".fm-key")?.textContent, r.querySelector(".fm-value")?.textContent]);
    expect(rows).toEqual([
      ["name", "qa"],
      ["description", "Senior QA engineer"],
      ["disallowedTools", "Edit, NotebookEdit, Agent, Workflow"],
      ["model", "inherit"],
      ["effort", "high"],
      ["color", "green"],
    ]);
    expect(doc.querySelector("h2")).toBeNull();
    expect(doc.querySelector("hr")).toBeNull();
    expect(doc.querySelector("p")?.textContent).toBe("You are a senior QA engineer.");
  });

  it("shows list values as chips and unquotes strings", async () => {
    const src = "---\ntitle: \"Release notes\"\ntags: [docs, \"web ui\"]\nowners:\n  - ann\n  - bo\n---\n# Body\n";
    const doc = new DOMParser().parseFromString(await renderMarkdown(src, false), "text/html");
    const rows = [...doc.querySelectorAll(".fm-row")].map((r) => [r.querySelector(".fm-key")?.textContent, [...r.querySelectorAll(".fm-chip")].map((c) => c.textContent)]);
    expect(rows).toEqual([
      ["title", []],
      ["tags", ["docs", "web ui"]],
      ["owners", ["ann", "bo"]],
    ]);
    expect(doc.querySelector(".fm-row .fm-value")?.textContent).toBe("Release notes");
    expect(doc.querySelector("h1")?.textContent).toBe("Body");
  });

  it("escapes front matter values", async () => {
    const doc = new DOMParser().parseFromString(await renderMarkdown("---\nname: <img src=x onerror=alert(1)>\n---\nhi\n", false), "text/html");
    expect(doc.querySelector("img")).toBeNull();
    expect(doc.querySelector(".fm-value")?.textContent).toBe("<img src=x onerror=alert(1)>");
  });

  it.each([
    ["a rule then text", "---\n\nJust text after a rule\n"],
    ["a block that is not key: value", "---\nnot yaml at all\n---\nbody\n"],
    ["a block mid-file", "intro\n\n---\nname: qa\n---\n"],
    ["no closing fence", "---\nname: qa\n\nbody\n"],
    ["nested maps", "---\nparent:\n  child: x\n  other: y\n---\nbody\n"],
  ])("leaves %s as Markdown", async (_n, src) => {
    const doc = new DOMParser().parseFromString(await renderMarkdown(src, false), "text/html");
    expect(doc.querySelector(".front-matter")).toBeNull();
  });

  const cardRows = async (src: string) => {
    const doc = new DOMParser().parseFromString(await renderMarkdown(src, false), "text/html");
    return [...doc.querySelectorAll(".fm-row")].map((r) => [r.querySelector(".fm-key")?.textContent, [...r.querySelectorAll(".fm-chip")].map((c) => c.textContent).join("|") || r.querySelector(".fm-value")?.textContent]);
  };

  it("reads Windows line endings, a byte-order mark and a ... closer", async () => {
    expect(await cardRows("\uFEFF---\r\nname: qa\r\ncolor: green\r\n...\r\nbody\r\n")).toEqual([
      ["name", "qa"],
      ["color", "green"],
    ]);
  });

  it("joins an indented continuation line onto its value", async () => {
    expect(await cardRows("---\ndescription: Senior QA engineer for\n  web surfaces\nmodel: inherit\n---\n")).toEqual([
      ["description", "Senior QA engineer for web surfaces"],
      ["model", "inherit"],
    ]);
  });

  it("keeps commas inside quoted list items and quotes inside values", async () => {
    expect(await cardRows('---\ntags: [a, "b, c"]\nnote: "a" and "b"\n---\n')).toEqual([
      ["tags", "a|b, c"],
      ["note", '"a" and "b"'],
    ]);
  });

  it("drops a trailing # comment from an unquoted value but not a quoted one", async () => {
    expect(await cardRows('---\nmodel: inherit # default\nlabel: "a # b"\n---\n')).toEqual([
      ["model", "inherit"],
      ["label", "a # b"],
    ]);
  });

  it("wraps output in a locked-down document", () => {
    const doc = previewDocument("<p>x</p>");
    expect(doc).toContain("default-src 'none'");
    expect(doc).not.toContain("script-src");
  });

  it("sizes its text with the app's text scale", () => {
    expect(previewDocument("<p>x</p>")).toContain("font:14px/1.65");
    const doc = previewDocument("<p>x</p>", 1.5);
    expect(doc).toContain("font:21px/1.65");
    expect(doc).toContain("code{font:18.75px");
  });
});

describe("chat links", () => {
  it("links bare URLs and URLs in inline code", () => {
    expect(renderChatMarkdown("see https://example.com/a?b=1")).toContain('<a href="https://example.com/a?b=1">');
    expect(renderChatMarkdown("open `https://example.com/x`")).toContain('<a href="https://example.com/x"><code>https://example.com/x</code></a>');
  });

  it("leaves other inline code and fenced URLs alone", () => {
    expect(renderChatMarkdown("run `curl https://example.com`")).not.toContain("<a ");
    expect(renderChatMarkdown("```\nhttps://example.com\n```")).not.toContain("<a ");
    const doc = new DOMParser().parseFromString(renderChatMarkdown('`https://x.com/"onmouseover="alert(1)`'), "text/html");
    expect(doc.querySelector("a")?.getAttributeNames()).toEqual(["href"]);
  });

  it("only opens web and mail links", () => {
    expect(openableUrl("https://example.com")).toBe("https://example.com");
    expect(openableUrl("mailto:a@b.c")).toBe("mailto:a@b.c");
    expect(openableUrl("javascript:alert(1)")).toBeNull();
    expect(openableUrl("file:///etc/passwd")).toBeNull();
    expect(openableUrl("src/main.rs")).toBeNull();
    expect(openableUrl(null)).toBeNull();
  });

  it("opens on ⌘-click or Enter, not a plain click, and only web and mail links", () => {
    expect(linkToOpen("https://example.com", { metaKey: true, keyboard: false })).toBe("https://example.com");
    expect(linkToOpen("https://example.com", { metaKey: false, keyboard: true })).toBe("https://example.com");
    expect(linkToOpen("https://example.com", { metaKey: false, keyboard: false })).toBeNull();
    expect(linkToOpen("src/main.rs", { metaKey: true, keyboard: true })).toBeNull();
  });

  it("puts the toolbar above the link, or below it near the window top", () => {
    const win = { width: 800, height: 600 };
    expect(linkToolbarPosition({ left: 100, top: 300, bottom: 318 }, win)).toEqual({ left: 100, bottom: 302 });
    expect(linkToolbarPosition({ left: 100, top: 20, bottom: 38 }, win)).toEqual({ left: 100, top: 40 });
    expect(linkToolbarPosition({ left: 790, top: 300, bottom: 318 }, win).left).toBe(728);
  });
});

describe("file links in chat (X30)", () => {
  // Every path counts as a project file, so these tests see the path rules alone.
  const md = (source: string) => renderChatMarkdown(source, () => true);

  it("links a project path in inline code", () => {
    expect(md("open `src/lib/chat.ts`")).toContain('<a href="src/lib/chat.ts" data-file="src/lib/chat.ts"><code>src/lib/chat.ts</code></a>');
  });

  it("links bare file names only with a file-type extension, and never paths that leave the project", () => {
    expect(md("see `README.md`")).toContain('<a href="README.md" data-file="README.md"><code>README.md</code></a>');
    expect(md("see `Cargo.toml:3`")).toContain('<a href="Cargo.toml" data-file="Cargo.toml" data-line="3">');
    for (const s of ["`item.text`", "`e.metaKey`", "`1.2.3`", "`../secret.txt`", "`src/../../x.md`", "`/etc/passwd.txt`", "`~/notes.md`", "`run src/a.ts`"]) {
      expect(md(s), s).not.toContain("<a ");
    }
  });

  it("links paths with a directory in plain text, keeping the punctuation around them", () => {
    expect(md("I changed apps/desktop/src/lib/markdown.ts:42, then (docs/specs/X9-chat-links.md).")).toBe(
      '<p>I changed <a href="apps/desktop/src/lib/markdown.ts" data-file="apps/desktop/src/lib/markdown.ts" data-line="42">apps/desktop/src/lib/markdown.ts:42</a>, then (<a href="docs/specs/X9-chat-links.md" data-file="docs/specs/X9-chat-links.md">docs/specs/X9-chat-links.md</a>).</p>\n',
    );
  });

  it("links prose paths with underscores and dotfiles", () => {
    expect(md("See pkg/__init__.py and config/.eslintrc.json, but __bold__ stays bold.")).toBe(
      '<p>See <a href="pkg/__init__.py" data-file="pkg/__init__.py">pkg/__init__.py</a> and <a href="config/.eslintrc.json" data-file="config/.eslintrc.json">config/.eslintrc.json</a>, but <strong>bold</strong> stays bold.</p>\n',
    );
    expect(md("`.eslintrc.json`")).toContain('data-file=".eslintrc.json"');
  });

  it("leaves bare names, versions, URLs and fenced code in plain text alone", () => {
    for (const s of ["Built on Node.js and README.md", "bump to 1.2.3", "and/or so", "see https://example.com/src/a.ts", "```\nsrc/a.ts\n```", "/etc/hosts.txt", "~/notes/a.md", "../up/a.md"]) {
      expect(md(s), s).not.toContain("data-file");
    }
  });

  it("marks Markdown links to project files as file links", () => {
    expect(md("[the spec](docs/specs/X9-chat-links.md)")).toBe('<p><a href="docs/specs/X9-chat-links.md" data-file="docs/specs/X9-chat-links.md">the spec</a></p>\n');
    expect(md("[home](https://example.com/a.md)")).not.toContain("data-file");
    expect(md("[up](../a.md)")).not.toContain("data-file");
  });

  it("opens a file link inside the session's worktree, at its line", () => {
    const click = { selecting: false };
    expect(fileToOpen({ file: "src/lib/chat.ts", line: "12" }, "/Users/me/repo", click)).toEqual({ path: "/Users/me/repo/src/lib/chat.ts", line: 12 });
    expect(fileToOpen({ file: "./README.md", line: null }, "/Users/me/repo/", click)).toEqual({ path: "/Users/me/repo/README.md" });
    expect(fileToOpen({ file: "../secret.md", line: null }, "/Users/me/repo", click)).toBeNull();
    expect(fileToOpen({ file: null, line: null }, "/Users/me/repo", click)).toBeNull();
    expect(fileToOpen({ file: "README.md", line: null }, "", click)).toBeNull();
  });

  it("opens nothing when the click ended a text selection", () => {
    expect(fileToOpen({ file: "src/lib/chat.ts", line: "12" }, "/Users/me/repo", { selecting: true })).toBeNull();
  });

  it("links only files that exist in the project when given its file list", () => {
    const files = new Set(["src/lib/chat.ts", "README.md"]);
    const exists = (path: string) => files.has(path);
    const html = renderChatMarkdown("Changed `src/lib/chat.ts:3`, ./README.md and src/lib/gone.ts; see `notes.md` and [old](docs/old.md).", exists);
    expect(html).toBe(
      '<p>Changed <a href="src/lib/chat.ts" data-file="src/lib/chat.ts" data-line="3"><code>src/lib/chat.ts:3</code></a>, <a href="./README.md" data-file="./README.md">./README.md</a> and src/lib/gone.ts; see <code>notes.md</code> and <a href="docs/old.md">old</a>.</p>\n',
    );
  });

  it("links no path while the project's file list is unknown", () => {
    expect(renderChatMarkdown("Changed `src/lib/chat.ts`, docs/specs/X9-chat-links.md and [it](src/a.ts).")).toBe(
      '<p>Changed <code>src/lib/chat.ts</code>, docs/specs/X9-chat-links.md and <a href="src/a.ts">it</a>.</p>\n',
    );
  });
});

describe("a task's description (X46)", () => {
  const parse = (html: string) => new DOMParser().parseFromString(html, "text/html").body;

  it("shows checklist items as ticked or unticked boxes", () => {
    // Jira's taskList as moonlet-trackers writes it.
    const body = parse(renderTaskMarkdown("- [ ] Add Evolve endpoints\n- [x] Add the alerting endpoint"));
    const items = [...body.querySelectorAll("li")].map((li) => [li.textContent?.trim(), li.querySelector("[aria-label]")?.getAttribute("aria-label")]);
    expect(items).toEqual([
      ["Add Evolve endpoints", "Not done"],
      ["Add the alerting endpoint", "Done"],
    ]);
  });

  it("shows an image as a link to it, named by its alt text", () => {
    const body = parse(renderTaskMarkdown("Before:\n\n![Safari console](https://example.com/console.png)\n\n![](https://example.com/after.png)"));
    expect(body.querySelector("img")).toBeNull();
    expect([...body.querySelectorAll("a")].map((a) => [a.getAttribute("href"), a.textContent])).toEqual([
      ["https://example.com/console.png", "Image: Safari console"],
      ["https://example.com/after.png", "Image"],
    ]);
  });

  it("leaves out HTML comments, as GitHub does, except in code", () => {
    // An issue template's hints, as `gh issue view --json body` prints them.
    const body = parse(renderTaskMarkdown("### Steps\n<!-- What did you do? -->\nPress Checkout.\n\n<!--\nScreenshots help.\n-->\n\n```html\n<!-- kept -->\n```"));
    expect(body.textContent?.replace(/\s+/g, " ").trim()).toBe("Steps Press Checkout. <!-- kept -->");
  });
});

describe("copying a code block (X87)", () => {
  const parse = (html: string) => new DOMParser().parseFromString(html, "text/html").body;
  const copyControls = (body: HTMLElement) => [...body.querySelectorAll('[role="button"][aria-label="Copy code"]')];

  it("copies a fenced block's code, without highlighting or the fence's final newline", () => {
    const body = parse(renderChatMarkdown('Run:\n\n```sh\ncd app\n\npnpm test -- --run "a b"\n```\n'));
    const [control] = copyControls(body);
    expect(codeToCopy(control)).toBe('cd app\n\npnpm test -- --run "a b"');
  });

  it("gives each block, fenced or indented, its own control, and inline code none", () => {
    const body = parse(renderChatMarkdown("Use `ls` here.\n\n```ts\nconst a = 1;\n```\n\nThen:\n\n    echo indented\n"));
    expect(copyControls(body).map((c) => codeToCopy(c))).toEqual(["const a = 1;", "echo indented"]);
  });

  it("puts the control on code blocks in a task's description too", () => {
    const body = parse(renderTaskMarkdown("Steps:\n\n```\nnpm ci\n```"));
    expect(copyControls(body).map((c) => codeToCopy(c))).toEqual(["npm ci"]);
  });

  it("copies nothing for a click on the code itself", () => {
    const body = parse(renderChatMarkdown("```js\nlet x = 2;\n```"));
    const code = body.querySelector("code")!;
    const keyword = body.querySelector(".hljs-keyword")!;
    expect(keyword.textContent).toBe("let");
    expect(codeToCopy(code)).toBeNull();
    expect(codeToCopy(keyword)).toBeNull();
  });

  it("copies for Enter or Space on the control, and for no other key", () => {
    const [control] = copyControls(parse(renderChatMarkdown("```\nmake build\n```")));
    expect(codeToCopy(control, "Enter")).toBe("make build");
    expect(codeToCopy(control, " ")).toBe("make build");
    expect(codeToCopy(control, "a")).toBeNull();
    expect(codeToCopy(control, "Tab")).toBeNull();
  });
});

describe("the user's own messages (X92)", () => {
  const parse = (html: string) => new DOMParser().parseFromString(html, "text/html").body;

  it("shows a fenced code block as code, with a copy control (X87)", () => {
    const body = parse(renderUserMarkdown("Why does this fail?\n\n```\nsomething\n```"));
    expect(body.querySelector("p")?.textContent).toBe("Why does this fail?");
    expect(body.querySelector("pre > code")?.textContent).toBe("something\n");
    expect(codeToCopy(body.querySelector('[aria-label="Copy code"]')!)).toBe("something");
  });

  it("keeps each line the user typed on its own line", () => {
    expect(renderUserMarkdown("first line\nsecond line")).toBe("<p>first line<br>\nsecond line</p>\n");
    // An agent's reply keeps Markdown's soft breaks.
    expect(renderChatMarkdown("first line\nsecond line")).toBe("<p>first line\nsecond line</p>\n");
  });

  it("shows HTML the user typed as text", () => {
    expect(renderUserMarkdown("why is <b>this</b> bold?")).toBe("<p>why is &lt;b&gt;this&lt;/b&gt; bold?</p>\n");
  });

  it("links a URL as agent replies do (X9), and leaves a path the user typed as text (X30)", () => {
    expect(renderUserMarkdown("see https://example.com/a and src/lib/chat.ts")).toBe('<p>see <a href="https://example.com/a">https://example.com/a</a> and src/lib/chat.ts</p>\n');
  });
});

describe("renderChatMarkdownAs: chat, task, user message and brief", () => {
  it("keeps every newline of a user message and of a subagent's brief (X92, X42), not of an agent reply or a task", () => {
    expect(renderChatMarkdownAs("Repo: /work/acme\nRead-only.", "brief")).toBe("<p>Repo: /work/acme<br>\nRead-only.</p>\n");
    expect(renderChatMarkdownAs("first line\nsecond line", "user")).toBe("<p>first line<br>\nsecond line</p>\n");
    expect(renderChatMarkdownAs("first line\nsecond line", "chat")).toBe("<p>first line\nsecond line</p>\n");
    expect(renderChatMarkdownAs("first line\nsecond line", "task")).toBe("<p>first line\nsecond line</p>\n");
  });

  it("shows a brief's numbered list as a list", () => {
    expect(renderChatMarkdownAs("Check:\n\n1. TLS\n2. Regions", "brief")).toBe("<p>Check:</p>\n<ol>\n<li>TLS</li>\n<li>Regions</li>\n</ol>\n");
  });
});

describe("isMarkdownPath (X26, X77)", () => {
  it("is true for Markdown files by extension, in any case", () => {
    for (const p of ["README.md", "docs/specs/X77-diff-tabs.md", "NOTES.MD", "post.markdown", "page.mdx"]) expect(isMarkdownPath(p)).toBe(true);
  });

  it("is false for anything else", () => {
    for (const p of ["app.ts", "notes.md.bak", "md", "docs.md/index.html", "README"]) expect(isMarkdownPath(p)).toBe(false);
  });
});

describe("a team wiki page (X142)", () => {
  const parse = (html: string) => new DOMParser().parseFromString(html, "text/html").body;

  it("shows an image as its alt text, loading nothing", () => {
    const body = parse(renderWikiMarkdown("Flow:\n\n![Release flow](https://example.com/flow.png) and ![](x.png)"));
    expect(body.querySelector("img")).toBeNull();
    expect([...body.querySelectorAll("em.wiki-alt")].map((e) => e.textContent)).toEqual(["Release flow", "Image"]);
  });

  it("keeps HTML as text and drops what could run", () => {
    const body = parse(renderWikiMarkdown('<img src=x onerror="alert(1)"> <b>bold</b>\n\n[x](javascript:alert(1))'));
    expect(body.querySelector("img, b")).toBeNull();
    expect(body.textContent).toContain('<img src=x onerror="alert(1)"> <b>bold</b>');
    expect(body.querySelector("a[href^='javascript']")).toBeNull();
  });

  it("drops bidi controls from the page's text, typed or as entities, so none reverses it", () => {
    const body = parse(renderWikiMarkdown("Run safe \u202etxt.exe and safe &#x202E;txt.exe, then &#x2067;b&#x2069; [link \u202ex](team/a.md)"));
    expect(body.textContent?.trim()).toBe("Run safe txt.exe and safe txt.exe, then b link x");
  });

  it("leaves a chat message's bidi controls as they are", () => {
    expect(parse(renderChatMarkdown("safe \u202etxt.exe")).textContent?.trim()).toBe("safe \u202etxt.exe");
  });

  it("puts a table in a box that scrolls sideways", () => {
    const body = parse(renderWikiMarkdown("| Host | Role |\n|---|---|\n| studio-mini | builds |"));
    expect(body.querySelector(".wiki-table > table td")?.textContent).toBe("studio-mini");
  });
});
