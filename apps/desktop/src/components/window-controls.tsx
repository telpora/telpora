import { useEffect, useState } from "react";
import { CopySimpleIcon, MinusIcon, SquareIcon, XIcon } from "@phosphor-icons/react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { cn } from "@telpora/ui";
import { isMac } from "../lib/platform";

export interface WindowControlsProps {
  className?: string;
}

/**
 * Native-style window controls (Minimize / Maximize / Close) for frameless
 * Windows and Linux windows (`decorations: false`). Hidden on macOS where
 * native Overlay traffic lights are rendered by the OS.
 */
export function WindowControls({ className }: WindowControlsProps) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (isMac) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    try {
      const win = getCurrentWindow();
      void win.isMaximized().then((m) => {
        if (active) setMaximized(m);
      });
      void win
        .onResized(async () => {
          const m = await win.isMaximized().catch(() => false);
          if (active) setMaximized(m);
        })
        .then((fn) => {
          if (active) unlisten = fn;
          else fn();
        });
    } catch {
      // Browser preview without Tauri runtime
    }
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  if (isMac) return null;

  const minimize = () => {
    try {
      void getCurrentWindow().minimize();
    } catch {
      // ignore outside Tauri
    }
  };

  const toggleMaximize = () => {
    try {
      void getCurrentWindow().toggleMaximize();
    } catch {
      // ignore outside Tauri
    }
  };

  const close = () => {
    try {
      void getCurrentWindow().close();
    } catch {
      // ignore outside Tauri
    }
  };

  return (
    <div className={cn("ml-1 flex items-center gap-0.5 border-l border-border/50 pl-2", className)}>
      <button
        type="button"
        onClick={minimize}
        aria-label="Minimize window"
        title="Minimize"
        className="flex size-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.07] hover:text-foreground"
      >
        <MinusIcon size={14} />
      </button>
      <button
        type="button"
        onClick={toggleMaximize}
        aria-label={maximized ? "Restore window" : "Maximize window"}
        title={maximized ? "Restore" : "Maximize"}
        className="flex size-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.07] hover:text-foreground"
      >
        {maximized ? <CopySimpleIcon size={12.5} /> : <SquareIcon size={12.5} />}
      </button>
      <button
        type="button"
        onClick={close}
        aria-label="Close window"
        title="Close"
        className="flex size-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-destructive/90 hover:text-destructive-foreground"
      >
        <XIcon size={14} />
      </button>
    </div>
  );
}
