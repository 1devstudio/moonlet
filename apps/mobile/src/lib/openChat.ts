// The conversation a phone screen shows, or why it could not be loaded (X81).

import { useEffect, useState } from "react";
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
  useEffect(() => {
    if (loaded) setFailed(null);
  }, [loaded]);
  return { st, error: failed?.key === key ? failed.text : null };
}
