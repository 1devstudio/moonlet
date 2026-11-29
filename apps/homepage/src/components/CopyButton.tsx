"use client";
// A button that copies `text` to the clipboard and says so for two seconds.
import { useEffect, useRef, useState } from "react";

export function CopyButton({ text }: { text: string }) {
  const [label, setLabel] = useState("Copy");
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const show = (next: string) => {
    setLabel(next);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setLabel("Copy"), 2000);
  };
  return (
    <button
      className="button button--sm"
      onClick={() => {
        if (!navigator.clipboard) return show("Select and copy");
        navigator.clipboard.writeText(text).then(() => show("Copied"), () => show("Select and copy"));
      }}
    >
      {label}
    </button>
  );
}
