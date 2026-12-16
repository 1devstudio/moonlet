// Unsaved edits on a workspace or project page (X43): leaving asks first
// (the leave guard), or waits for a save that is running, and ⌘↵ saves.

import { useEffect, useRef } from "react";
import { closeRequest } from "../../lib/projectSettings";
import { saveEnded, setLeaveGuard } from "../../lib/settingsNavigation";
import { saveKeySaves } from "../../lib/settingsPage";

export function useUnsaved(state: { dirty: boolean; saving: boolean; message: string }, save: () => void) {
  const current = useRef(state);
  // Read before the save's render locks the fields, which drops their focus.
  const focused = useRef<HTMLElement | null>(null);
  if (state.saving && !current.current.saving) focused.current = document.activeElement as HTMLElement | null;
  current.current = state;
  const saveNow = useRef(save);
  saveNow.current = save;
  useEffect(() => {
    setLeaveGuard(() => ({ state: closeRequest({ saving: current.current.saving, parseError: false, dirty: current.current.dirty }), message: current.current.message }));
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Enter" || !(e.metaKey || e.ctrlKey)) return;
      const ok = saveKeySaves({
        dialogShown: !!document.querySelector('[role="dialog"]:not([inert] *)'),
        // A form inside the page, such as New profile, keeps its own Enter.
        inOwnForm: e.target instanceof Element && !!e.target.closest("[data-own-enter]"),
        searching: !!document.querySelector("[data-settings-searching]"),
      });
      if (!ok) return;
      e.preventDefault();
      e.stopPropagation();
      saveNow.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      setLeaveGuard(null);
      window.removeEventListener("keydown", onKey, true);
    };
  }, []);
  // After the render that ends a save, so the guard reads what it left.
  const wasSaving = useRef(false);
  useEffect(() => {
    if (wasSaving.current && !state.saving) {
      const leaving = saveEnded();
      // Staying: the field gets its focus back, unless the user moved it.
      if (!leaving && document.activeElement === document.body) focused.current?.focus({ preventScroll: true });
    }
    wasSaving.current = state.saving;
  }, [state.saving]);
}
