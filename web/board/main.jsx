// The Board: Excalidraw (MIT) inside aocsql, saved as a standard .excalidraw file that
// excalidraw.com and Quiet also open. Loaded on demand by the UI's Board tab.

import { createRoot } from "react-dom/client";
import {
  CaptureUpdateAction,
  Excalidraw,
  convertToExcalidrawElements,
  serializeAsJSON,
} from "@excalidraw/excalidraw";
import "@excalidraw/excalidraw/index.css";

// Fonts are served beside this file (./fonts/<Family>/…), never from a CDN.
window.EXCALIDRAW_ASSET_PATH = new URL("./", import.meta.url).href;

const UI = {
  canvasActions: { loadScene: true, export: { saveFileToDisk: true }, saveToActiveFile: false, toggleTheme: false, clearCanvas: true },
};

/// Mount a board into `el`. `scene` is a parsed .excalidraw file (or null); `onChange`
/// fires when the drawing (not just the view) changes.
export function mount(el, { scene, theme, onChange }) {
  let api = null, lastVersion = -1, resolveReady;
  const root = createRoot(el);
  const version = () => api.getSceneElementsIncludingDeleted().reduce((s, e) => s + e.version, 0);
  const board = {
    ready: new Promise((r) => { resolveReady = r; }),
    /// Excalidraw has light and dark; follow the UI's theme.
    setTheme: (t) => render(t),
    unmount: () => root.unmount(),
    /// The scene as .excalidraw JSON (deleted elements dropped).
    json: () => serializeAsJSON(api.getSceneElements(), api.getAppState(), api.getFiles(), "local"),
    isEmpty: () => api.getSceneElements().length === 0,
    /// Add elements from Excalidraw's skeleton API right of what's there, and bring them
    /// into view.
    async add(skeleton) {
      // Text is measured when it's created: load the fonts it uses first, or it gets clipped.
      await Promise.all(["Excalifont", "Cascadia"].map((f) => document.fonts.load(`20px "${f}"`).catch(() => {})));
      const existing = api.getSceneElements();
      const right = existing.reduce((m, e) => Math.max(m, e.x + (e.width ?? 0)), 0);
      const dx = existing.length ? right + 120 : 0;
      const els = convertToExcalidrawElements(skeleton.map((s) => ({ ...s, x: (s.x ?? 0) + dx })), { regenerateIds: false });
      api.updateScene({ elements: [...api.getSceneElementsIncludingDeleted(), ...els], captureUpdate: CaptureUpdateAction.IMMEDIATELY });
      api.scrollToContent(els, { fitToContent: true, animate: true });
      onChange?.();
    },
  };
  const render = (t) => root.render(
    <Excalidraw
      initialData={scene ? { elements: scene.elements ?? [], appState: { ...(scene.appState ?? {}), theme: t }, files: scene.files ?? {} } : { appState: { theme: t } }}
      theme={t}
      UIOptions={UI}
      excalidrawAPI={(a) => { if (!api) { api = a; resolveReady(); } }}
      onChange={() => {
        if (!api) return;
        const v = version();
        if (lastVersion === -1) { lastVersion = v; return; }
        if (v !== lastVersion) { lastVersion = v; onChange?.(); }
      }}
    />,
  );
  render(theme);
  return board;
}
