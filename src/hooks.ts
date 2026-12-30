import { useEffect, useRef, useState } from "react";

export function useCopyFlash(
  durationMs = 1500,
): [boolean, (text: string) => Promise<void>] {
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
    };
  }, []);

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
      timerRef.current = window.setTimeout(() => setCopied(false), durationMs);
    } catch {
      // Clipboard may be restricted in headless/sandboxed webview
    }
  }

  return [copied, copy];
}

export function useModalDialog(isOpen: boolean, onBeforeOpen?: () => void) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const onBeforeOpenRef = useRef(onBeforeOpen);
  onBeforeOpenRef.current = onBeforeOpen;

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (isOpen && !dialog.open) {
      onBeforeOpenRef.current?.();
      dialog.showModal();
    } else if (!isOpen && dialog.open) {
      dialog.close();
    }
  }, [isOpen]);

  return dialogRef;
}
