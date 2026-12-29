# ADR 0017: A teammate has a separate chat for each channel it is in

- **Status:** proposed (2026-12-20); to be built in X145
- **Changes:** [X127](../specs/X127-teammates.md)'s "one chat that never ends": that stays true of the teammate's one-to-one chat, which is no longer its only chat.

## Context

X127 gives each teammate one chat. If channels woke that chat, it would mix the user's one-to-one requests with the talk of several channels. A long one-to-one turn would hold up channel replies, and tagging a session with its channel would depend on tracking which turn was about which channel.

## Decision

A teammate has a **channel chat** for each channel it is in. The chat starts at the teammate's first wake in that channel and ends when the channel is archived; reopening the channel starts a new one. A channel chat has the same instructions, memory, folders, modes and limits as the teammate's one-to-one chat. Its first message carries the channel's goal, its pinned state and its recent posts. A session started from a channel chat belongs to that channel.

## Consequences

- The X132 daily spend limit adds up all of a teammate's chats, and the sessions they started.
- Pausing a teammate pauses its channel chats. Letting it go removes it from its channels, which each get a post saying so.
- A channel chat that ends keeps its transcript, which the channel's posts link to ([X150](../specs/X150-a-teammates-session-in-a-channel.md)).
- Each channel chat is a paid conversation. The runaway pause and the cap on posts per hour bound what channels spend.
