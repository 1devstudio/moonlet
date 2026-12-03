// When a screen fails to draw, React removes the whole app and the phone
// shows only the background. This says so instead and offers a reload.

import { Component, type ErrorInfo, type ReactNode } from "react";
import { Btn } from "./ui";

export class Crash extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    // main.tsx sends console errors to the app log.
    console.error(error, info.componentStack);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div role="alert" className="flex h-full flex-col justify-center gap-3 bg-bg px-6" style={{ paddingTop: "var(--safe-top)", paddingBottom: "var(--safe-bottom)" }}>
        <div className="text-[17px] font-semibold">This screen failed to draw</div>
        <p className="selectable m-0 font-mono text-[12.5px] leading-snug break-words text-muted">{error.message}</p>
        <Btn tone="primary" onClick={() => location.reload()}>
          Reload
        </Btn>
      </div>
    );
  }
}
