// The messages between the web page (web.ts) and the worker that runs the Go core (worker.ts).

export type ToWorker =
  | { type: "call"; n: number; id: string; params: string }
  | { type: "upload"; n: number; files: { name: string; bytes: Uint8Array }[] } // answered with the files' paths
  | { type: "want"; path: string }; // send this file back once a command has written it

export type FromWorker =
  | { type: "ready" }
  | { type: "busy-elsewhere" } // another tab has the library open
  | { type: "failed"; text: string }
  | { type: "save-failed"; text: string }
  | { type: "done"; n: number; ok: boolean; text: string }
  | { type: "emit"; name: string; data: string }
  | { type: "file"; path: string; bytes: Uint8Array };
