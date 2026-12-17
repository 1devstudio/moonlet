// The conversation a phone screen shows, or why it could not be loaded (X81).

import { useLayoutEffect, useState } from "react";
import { chatKey, useChat, useChatOnScreen } from "@desktop/lib/chat";
import { errorText } from "./busy";

/** Chat `id`, on screen: its state once loaded, and until then what the last
 *  try to load it failed with. */
export function useOpenChat(host: string, id: number) {
  const key = chatKey(host, id);
  const st = useChat((s) => s.chats[key]);
  const [failed, setFailed] = useState<{ key: string; text: string } | null>(null);
  useChatOnScreen(host, id, true, (e) => {
    console.error(e);
    setFailed({ key, text: errorText(e) });
  });
  const loaded = !!st;
  // Each try starts without the failure of an earlier one, before it paints.
  useLayoutEffect(() => setFailed(null), [key, loaded]);
  return { st, error: failed?.key === key ? failed.text : null };
}
