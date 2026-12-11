// Stand-in for @excalidraw/mermaid-to-excalidraw: Mermaid (≈4 MB) isn't shipped with aocsql's
// Board, to keep the binary lean. Excalidraw shows this error in its text-to-diagram dialog.
export async function parseMermaidToExcalidraw() {
  throw new Error("Mermaid diagrams aren't included in aocsql's Board. Draw it, or paste it at excalidraw.com.");
}
