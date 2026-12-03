# X125 — Privacy policy, terms of use and support page

- **Status:** implemented (texts await the owner's review; not legal advice)
- **Priority / phase:** P1 · phase 4 (App Store release blocker)
- **PRD refs:** X40 (phone app), X85 (website)
- **Related ADRs:** [0008](../adr/0008-phone-link-over-tailscale.md) (phone link over Tailscale)
- **Related specs:** X123 (App Review demo mode), X124 (push notifications, built in parallel), X126 (iPad layout)

## Summary

The App Store needs a privacy policy URL and a support URL before the iPhone app can be published, and App Store Connect asks for App Privacy ("nutrition label") and export-compliance answers. moonlet had none of these. This spec adds three pages to the website, `/privacy`, `/terms` and `/support`, written from an audit of what the apps actually do (below), links them from the site footer, the desktop's Settings and the phone's Hosts screen, and records the App Store Connect answers.

User decisions (2026-12-03): the operator is the company **1devstudio**; no contact email, contact goes through GitHub (issues and private security advisories); the site's domain is **moonlet.sh**.

## User journey

1. A visitor to moonlet.sh scrolls to the footer and clicks **Privacy**, **Terms** or **Support**.
2. App Review, or a user in the App Store, follows the privacy policy and support URLs to `https://moonlet.sh/privacy` and `https://moonlet.sh/support`.
3. On the Mac, the user opens **Settings › General › About** (or searches Settings for "privacy") and clicks **Privacy**, **Terms** or **Support**; the page opens in the browser.
4. On the iPhone, the user opens **Hosts**, scrolls to **About** and taps **Privacy policy**, **Terms of use** or **Support**; the page opens in Safari.

## Behaviour and acceptance criteria

- [x] `/privacy`, `/terms` and `/support` are static pages built from `apps/homepage/content/legal/{privacy,terms,support}.md`, each with a title, a description and a "Last updated" date from its front matter. (`legal.test.ts`: "has a privacy policy, terms of use and a support page"; build output lists the three routes)
- [x] A legal page whose front matter lacks a title or an `updated` date that is a real `YYYY-MM-DD` day, or a linked page with no file, fails the build with the file's name. (`legal.test.ts`: `parseLegal` and `legalPage` tests)
- [x] The site footer, on the homepage and the legal pages, links Docs, GitHub, Release notes, Specs, Security, **Privacy**, **Terms** and **Support**. (`legal.test.ts`: "puts Privacy, Terms and Support in the site footer"; manual: screenshots)
- [x] The apps link `https://moonlet.sh/privacy`, `/terms` and `/support`, one constant (`apps/desktop/src/lib/legalLinks.ts`) shared by the desktop and the phone, and each link is a page the site builds. (`legal.test.ts`: "gives the apps https://moonlet.sh links that land on a page the site has")
- [x] Desktop: **Settings › General** ends with an **About** section whose row "Privacy policy, terms and support" has **Privacy**, **Terms** and **Support** buttons that open the pages in the browser; Settings search finds it by "privacy", "terms", "support" and "legal". (`settingsSearch.test.ts`: "finds the privacy policy, terms and support links (X125)")
- [x] Phone: **Hosts** ends with an **About** list: Privacy policy, Terms of use, Support, each opening the page in Safari. (manual: seen in the X123 demo in headless Chrome at 390 px, 2026-12-03; not yet on a device)
- [x] The privacy policy keeps a `## Push notifications` section for X124 to fill in. (`legal.test.ts`: "keeps a push notifications section in the privacy policy for X124 to fill in")
- [x] The iPhone app declares `ITSAppUsesNonExemptEncryption = false` in `Info.ios.plist` and the generated `Info.plist`. (manual: `plutil -lint`; the audit below)

## UI

- Website: the legal pages use the docs' top bar (brand, Docs, Privacy, Terms, Support, Download) and the docs' prose styles in one column, then the site footer. The footer moved from the homepage into `SiteFooter`, shared by both.
- Desktop: an **About** section at the end of Settings › General, one `Row` with three small buttons.
- Phone: an **About** eyebrow at the end of Hosts, a three-row card with an external-link icon, and the line "moonlet collects no data. The app talks to your own Macs over Tailscale, and loads project pictures from GitHub."

## Protocol and RPCs

None.

## Data and config

None. The pages are Markdown in `apps/homepage/content/legal/`; the URLs are in `apps/desktop/src/lib/legalLinks.ts`.

## The audit (2026-12-03, main ceb0953)

What the texts rest on. Re-check it when any of these change.

**Collected by 1devstudio:** nothing. No analytics, telemetry, crash reporting or advertising dependency or code in the desktop, mobile or homepage apps or the Rust crates (searched Cargo.lock and every package.json for Sentry, PostHog, Mixpanel, Amplitude, Datadog, Bugsnag, OpenTelemetry, Plausible, Firebase, Vercel analytics). No server run by 1devstudio receives data; the only 1devstudio-controlled endpoint is GitHub Releases.

**Desktop and daemon network calls:**

- App updater: GET `https://github.com/1devstudio/moonlet/releases/latest/download/latest.json` (no version or target in the URL), 10 s after launch then hourly while **Check for updates automatically** is on (default on). Minisign-signed.
- Claude Code version: GET `https://registry.npmjs.org/-/package/@anthropic-ai/claude-code/dist-tags`, UA `moonlet/<version>`, same schedule and switch. `claude update` runs the CLI.
- Daemon self-update: GitHub release assets, only when a Mac asks a host to update.
- GitHub: only through the user's `gh` CLI and its login. Avatars from `github.com/<owner>.png` and `avatars.githubusercontent.com`.
- Trackers, from the desktop's Rust process (the daemon never sees a token): Linear (`api.linear.app`, PKCE OAuth with a loopback redirect `127.0.0.1:53682`, or an API key), Jira Cloud (`*.atlassian.net`/`*.jira.com`, email + API token), ClickUp (`api.clickup.com`, personal token). No OAuth proxy.
- Cloud workers, from the user's central host: Hetzner (`api.hetzner.cloud`), Google Cloud (`compute.googleapis.com`, `oauth2.googleapis.com`), Tailscale API (`api.tailscale.com`). A new machine's first-boot script downloads Tailscale's and moonlet's installers.
- Between the user's machines: Tailscale tailnet TCP (port 47428, plain TCP inside WireGuard, authenticated by pairing code or device token) and the user's own SSH. The central host is one of the user's machines.
- Agents: `claude` and `codex` run as subprocesses with their own logins; moonlet makes no call to Anthropic's or OpenAI's APIs.
- Webview CSP: `connect-src 'self' ipc:`; images only from GitHub; fonts local; design cards `connect-src 'none'`.

**Stored on the Mac / host:** `~/.moonlet` (sessions, account log, PR cache, tracker config without tokens, `cloud.json` 0600 with cloud tokens, `link.json` 0600, `mobile.json` with phone token hashes, logs). Keychain item `dev.onedevstudio.moonlet.trackers` holds tracker tokens and tailnet host tokens. moonlet reads Claude Code transcripts and shell history locally.

**iPhone app:**

- Network: plain TCP to the paired Mac's Tailscale addresses only; avatar images from `avatars.githubusercontent.com` (CSP `connect-src 'self' ipc:`). Links open in Safari on a tap. No push, no update check, no remote fonts.
- Stored: per paired Mac, a device token in the iOS Keychain (`AccessibleWhenUnlockedThisDeviceOnly`, not backed up, deleted on Forget); `macs.json` (id, name, addresses); localStorage `moonlet.mobile.settings`, `moonlet.mobile.seen`, `moonlet.mobile.tasks.waiting`.
- Device features: camera for the pairing QR code only (nothing kept); Face ID (local check); haptics; clipboard write on tap. No photos, contacts, location, microphone, IDFA/IDFV, push token.
- Tailscale is the separate Tailscale iOS app; the app embeds no VPN or tsnet.

**Encryption in the iPhone build:** `cargo tree -p moonlet-mobile --target aarch64-apple-ios -e normal` contains no TLS or cipher crate (no rustls, ring, aws-lc, openssl, native-tls, chacha, aes, x25519, ed25519). `reqwest` comes in through Tauri with only the `json` and `stream` features (no TLS backend), `sha2` is hashing only, `security-framework` is Apple's Keychain API. The only encryption the app uses is Apple's (Keychain, WebKit's HTTPS for avatars); the tunnel to the Mac is the Tailscale app's.

## App Store Connect answers

Draft answers for the owner to enter; not legal advice.

**App Privacy › Data collection:** "No, we do not collect data from this app." Apple counts data as collected when it is sent off the device to the developer or a third party in a way that lasts longer than the request. The app sends data only to the user's own Mac (which the user runs, not the developer) and avatar requests to GitHub, which Apple's definition does not count as collection by the developer. Result: **Data Not Collected**. Revisit when X124 adds a push relay: a push token sent to a 1devstudio relay is collected data (likely "Identifiers › Device ID" or "Other data", for App Functionality, not linked to identity, not used for tracking).

**Privacy policy URL:** `https://moonlet.sh/privacy`. **Support URL:** `https://moonlet.sh/support`. **Marketing URL** (optional): `https://moonlet.sh`.

**Export compliance:** "Does your app use encryption?" — the build sets `ITSAppUsesNonExemptEncryption = false`, so App Store Connect does not ask per build. If asked: the app uses only encryption built into Apple's operating system (Keychain, HTTPS through WebKit) and none of its own; it qualifies for the exemption and needs no documentation or French declaration.

## Push notifications (X124)

X124 is building push notifications in parallel and may add a relay that receives minimal data (for example the device's APNs token and a short notification text). When it lands:

1. Replace the `## Push notifications` section of `apps/homepage/content/legal/privacy.md` (it has an HTML comment saying what to add): what the relay receives, who runs it, how long it keeps it, and how to turn notifications off. Update the Summary's "We run no server" bullet if a 1devstudio relay sees any data.
2. Change the App Privacy answer above from Data Not Collected.
3. Bump `updated` in the privacy policy's front matter.
4. If the relay uses TLS from the app's own code (not Apple's), revisit the export-compliance answer.

## Security considerations

The pages are static; the app links are fixed `https://` constants opened with the opener plugin's default scope. No user input crosses a boundary.

## Out of scope

- A privacy manifest (`PrivacyInfo.xcprivacy`). None exists; Tauri/WebKit may use required-reason APIs (file timestamps, disk space). Check Xcode's privacy report on the next archive and add one if App Store Connect warns.
- A contact email (user chose GitHub only).
- Cookie banner: the website sets no cookies and loads no analytics (no Vercel Analytics in the site).

## Test plan

- `apps/homepage/src/lib/legal.test.ts`: front matter parsing and failures, the three pages exist, the X124 section is there, footer links, app links resolve to built pages.
- `apps/desktop/src/lib/settingsSearch.test.ts`: the About row is found by privacy, terms, support, legal.
- Manual: `pnpm --filter @moonlet/homepage build` lists `/privacy`, `/support`, `/terms`; headless Chrome screenshots at 1280 px and 390 px (2026-12-03). The phone's About list seen in the X123 demo in headless Chrome at 390 px; not yet on a device or simulator.

## Open questions

- The texts need the owner's review (and a lawyer's, if wanted) before the site goes live. Governing law and venue are deliberately not named; add them if 1devstudio wants them.
- moonlet.sh must serve the site (Vercel project + domain) before the App Store URLs work.
