import { beforeEach, describe, expect, it, vi } from "vitest";

type Call = { cmd: string; size: number; headers: Record<string, string> };
const calls: Call[] = [];
let staged: number[] = [];
vi.mock("@tauri-apps/api/core", () => ({
  convertFileSrc: (p: string) => p,
  invoke: async (cmd: string, body: unknown, options?: { headers?: Record<string, string> }) => {
    calls.push({ cmd, size: body instanceof Uint8Array ? body.length : -1, headers: options?.headers ?? {} });
    if (cmd === "media_upload_begin") return "up-1";
    if (cmd === "media_upload_chunk") staged = staged.concat(Array.from(body as Uint8Array));
  },
}));
const { api } = await import("./api");

const MB = 1 << 20;
const bytes = (n: number) => Uint8Array.from({ length: n }, (_, i) => i % 251);
beforeEach(() => {
  calls.length = 0;
  staged = [];
});

// Android sends a body as a list of numbers in text: a 22 MB dictionary in one piece took 1.8 GB and stopped the page for 13 s.
describe("files sent to the core", () => {
  it("go up in pieces when they are large, and the command only names them", async () => {
    const file = new File([bytes(2 * MB + 5)], "big.zip");
    await api.importDictionary("es", file);
    expect(calls.map((c) => [c.cmd, c.size])).toEqual([
      ["media_upload_begin", -1],
      ["media_upload_chunk", MB],
      ["media_upload_chunk", MB],
      ["media_upload_chunk", 5],
      ["import_dictionary", 0],
    ]);
    expect(calls.at(-1)!.headers).toEqual({ "x-language": "es", "x-staged-id": "up-1" });
    expect(Buffer.from(staged).equals(Buffer.from(bytes(2 * MB + 5)))).toBe(true);
  });
  it("go along with the command when they are small", async () => {
    await api.importEpub("es", new File([bytes(100)], "a b.epub"));
    expect(calls).toEqual([{ cmd: "import_epub", size: 100, headers: { "x-language": "es", "x-filename": "a%20b.epub" } }]);
  });
  it("are never sent whole when large, whatever they are", async () => {
    const big = () => new File([bytes(MB + 1)], "x");
    await api.importEpub("es", big());
    await api.setupKeepList("es", big());
    await api.setupReadText(big());
    await api.inspectExtension(big());
    await api.installExtension(big());
    expect(calls.filter((c) => c.size > MB)).toEqual([]);
  });
});
