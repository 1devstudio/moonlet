// What a channel's composer and feed do as posts come and go (X146, X147):
// pure, for the Mac and the phone.

/** The composer's text once `sent` could not be sent: it goes before what was typed since. */
export const putBack = (sent: string, now: string): string => [sent, now].filter(Boolean).join("\n");

/** Where a feed is, and what it shows: `view` names the channel and the filter, `mine` says the last post is the user's. */
export interface FeedAt {
  top: number;
  height: number;
  client: number;
  view: string;
  first: number;
  last: number;
  mine: boolean;
}

/** Where the feed is once the user scrolled it: what is in it may have grown since, as work opened in it does. */
export const feedScrolled = (was: FeedAt, el: { scrollTop: number; scrollHeight: number; clientHeight: number }): FeedAt => ({ ...was, top: el.scrollTop, height: el.scrollHeight, client: el.clientHeight });

/** How near its end a feed counts as read to the end, in px. */
const NEAR = 80;

/** Where the feed scrolls to once it shows `now`, or null to stay: to its end when it opens, when the user posts and while they are there; earlier posts leave what is read in place. */
export function feedScroll(was: FeedAt | null, now: FeedAt): number | null {
  if (!was || was.view !== now.view || was.last === 0) return now.height;
  if (now.first < was.first) return was.top + now.height - was.height;
  const atEnd = was.height - was.top - was.client < NEAR;
  return atEnd || (now.last > was.last && now.mine) ? now.height : null;
}
