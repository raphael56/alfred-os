"use client";

import { useEffect, useRef, useCallback } from "react";

interface SshTerminalProps {
  host: string;
  user: string;
  label: string;
  onClose: () => void;
}

export default function SshTerminal({ host, user, label, onClose }: SshTerminalProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<import("@xterm/xterm").Terminal | null>(null);
  const wsRef = useRef<WebSocket | null>(null);

  const handleClose = useCallback(() => {
    wsRef.current?.close();
    termRef.current?.dispose();
    onClose();
  }, [onClose]);

  useEffect(() => {
    if (!containerRef.current) return;

    let term: import("@xterm/xterm").Terminal;
    let ws: WebSocket;
    let ro: ResizeObserver;
    let cancelled = false;

    (async () => {
      const { Terminal } = await import("@xterm/xterm");
      const { FitAddon } = await import("@xterm/addon-fit");

      if (cancelled || !containerRef.current) return;

      term = new Terminal({
        cursorBlink: true,
        fontSize: 13,
        fontFamily: '"JetBrains Mono", "Fira Code", "Cascadia Code", monospace',
        theme: {
          background: "#030712",
          foreground: "#e5e7eb",
          cursor: "#3b82f6",
          selectionBackground: "#3b82f650",
          black: "#1f2937",
          brightBlack: "#374151",
          red: "#ef4444",
          brightRed: "#f87171",
          green: "#22c55e",
          brightGreen: "#4ade80",
          yellow: "#eab308",
          brightYellow: "#facc15",
          blue: "#3b82f6",
          brightBlue: "#60a5fa",
          magenta: "#a855f7",
          brightMagenta: "#c084fc",
          cyan: "#06b6d4",
          brightCyan: "#22d3ee",
          white: "#e5e7eb",
          brightWhite: "#f9fafb",
        },
      });

      const fitAddon = new FitAddon();
      term.loadAddon(fitAddon);
      term.open(containerRef.current);
      fitAddon.fit();
      termRef.current = term;

      const backendHost = window.location.hostname;
      const wsUrl = `ws://${backendHost}:8080/terminal/ws?host=${encodeURIComponent(host)}&user=${encodeURIComponent(user)}`;
      ws = new WebSocket(wsUrl);
      wsRef.current = ws;
      ws.binaryType = "arraybuffer";

      ws.onopen = () => {
        term.writeln(`\x1b[32mConnecté à ${label} (${host})\x1b[0m`);
        term.writeln(`\x1b[90mCtrl+D ou 'exit' pour fermer\x1b[0m\r\n`);
        setTimeout(() => term.focus(), 50);
      };

      ws.onmessage = (e) => {
        if (e.data instanceof ArrayBuffer) {
          term.write(new Uint8Array(e.data));
        } else {
          term.write(e.data);
        }
      };

      ws.onerror = () => term.writeln("\r\n\x1b[31mErreur de connexion WebSocket\x1b[0m");

      ws.onclose = () => term.writeln("\r\n\x1b[33mSession SSH fermée\x1b[0m");

      term.onData((data) => {
        if (ws.readyState === WebSocket.OPEN) {
          ws.send(new TextEncoder().encode(data));
        }
      });

      ro = new ResizeObserver(() => fitAddon.fit());
      ro.observe(containerRef.current);
    })();

    return () => {
      cancelled = true;
      ro?.disconnect();
      ws?.close();
      term?.dispose();
      wsRef.current = null;
      termRef.current = null;
    };
  }, [host, user, label]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") handleClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [handleClose]);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/80 backdrop-blur-sm"
      onClick={(e) => { if (e.target === e.currentTarget) handleClose(); }}
    >
      <div className="flex flex-col w-[95vw] max-w-5xl h-[80vh] rounded-2xl border border-gray-700 bg-gray-950 shadow-2xl overflow-hidden">
        <div className="flex items-center justify-between px-4 py-2.5 border-b border-gray-800 bg-gray-900 shrink-0">
          <div className="flex items-center gap-3">
            <div className="flex gap-1.5">
              <div className="w-3 h-3 rounded-full bg-red-500/80" />
              <div className="w-3 h-3 rounded-full bg-yellow-500/80" />
              <div className="w-3 h-3 rounded-full bg-green-500/80" />
            </div>
            <span className="text-sm text-gray-300 font-mono">
              {user}@{label}
            </span>
            <span className="text-xs text-gray-600 font-mono">{host}</span>
          </div>
          <button
            onClick={handleClose}
            className="text-gray-500 hover:text-gray-200 transition-colors p-1"
            title="Fermer (Échap)"
          >
            <svg className="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" strokeWidth={2}>
              <path strokeLinecap="round" strokeLinejoin="round" d="M6 18L18 6M6 6l12 12" />
            </svg>
          </button>
        </div>

        <div
          ref={containerRef}
          className="flex-1 p-2"
          style={{ minHeight: 0 }}
          onClick={() => termRef.current?.focus()}
        />
      </div>
    </div>
  );
}
