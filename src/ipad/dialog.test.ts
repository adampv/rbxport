// How the iPad's own file dialogs answer upstream's questions.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { __setBackend } from "../ipc/client";
import type { Backend } from "../ipc/types";

const engine = vi.hoisted((): { asked: [string, unknown][]; answers: Record<string, unknown> } => ({ asked: [], answers: {} }));
vi.mock("../ipc/invoke", () => ({
  tauriInvoke: () => Promise.resolve((command: string, args: unknown) => {
    engine.asked.push([command, args]);
    return Promise.resolve(engine.answers[command]);
  }),
}));

const { open, save, takeWritten } = await import("./dialog");

beforeEach(() => { engine.asked.length = 0; engine.answers = {}; takeWritten(); });

describe("choosing files", () => {
  const filters = (...extensions: string[]) => [{ name: "x", extensions }];

  it("keeps songs, reads other files once and uses folders where they are", async () => {
    engine.answers["ipad_choose"] = { paths: ["/a", "/b"], faults: [] };
    expect(await open({ multiple: true, filters: filters("mp3", "wav") })).toEqual(["/a", "/b"]);
    expect(await open({ multiple: false, filters: filters("xml") })).toBe("/a");
    expect(await open({ multiple: false, filters: filters("JPG", "png") })).toBe("/a");
    expect(await open({ multiple: true, directory: true })).toEqual(["/a", "/b"]);
    // Upstream's Relocate asks for one file, and names no ending when the song has none.
    expect(await open({ multiple: false })).toBe("/a");
    expect(engine.asked.map(([, args]) => args)).toEqual([
      { kind: "song", several: true, endings: ["mp3", "wav"] },
      { kind: "file", several: false, endings: ["xml"] },
      { kind: "file", several: false, endings: ["JPG", "png"] },
      { kind: "folder", several: true, endings: [] },
      { kind: "song", several: false, endings: [] },
    ]);
  });

  it("answers null when the person cancelled, as Tauri does", async () => {
    engine.answers["ipad_choose"] = { paths: [], faults: [] };
    expect(await open({ multiple: true })).toBeNull();
    expect(await open({ multiple: false })).toBeNull();
  });

  it("names the songs that arrived damaged, and keeps them all", async () => {
    const tell = vi.fn(() => Promise.resolve());
    __setBackend({ tell } as Partial<Backend> as Backend);
    engine.answers["ipad_choose"] = { paths: ["/a.mp3", "/b.mp3"], faults: ["b.mp3: Cut off: only 2:10 of 6:31 is there."] };
    expect(await open({ multiple: true })).toEqual(["/a.mp3", "/b.mp3"]);
    expect(tell).toHaveBeenCalledExactlyOnceWith(expect.stringContaining("b.mp3: Cut off"), "Damaged songs");
  });
});

describe("keeping a file", () => {
  /** Upstream asks where to write, and writes. */
  const upstream = {
    exportXml: async (): Promise<number | null> => ((await save({ defaultPath: "rekordbox.xml" })) === null ? null : 7),
    exportPlaylistFile: async () => { await save({ defaultPath: "House/Techno.m3u8" }); throw new Error("no room"); },
    saveLogText: (): Promise<true | null> => Promise.resolve(null),
  };
  const client = async () => { __setBackend(upstream as unknown as Backend); return (await import("./client")).getBackend(); };

  it("asks where to keep it only after it was written", async () => {
    const ipad = await client();
    engine.answers = { ipad_new_file: "/tmp/1/rekordbox.xml", ipad_hand_over: true };
    expect(await ipad.exportXml()).toBe(7);
    expect(engine.asked).toEqual([["ipad_new_file", { name: "rekordbox.xml" }], ["ipad_hand_over", { file: "/tmp/1/rekordbox.xml" }]]);
    engine.answers["ipad_hand_over"] = false;
    expect(await ipad.exportXml()).toBeNull();
    engine.asked.length = 0;
    await expect(ipad.exportPlaylistFile("1", "House/Techno", "m3u8")).rejects.toThrow("no room");
    expect(engine.asked.map(([command]) => command)).toEqual(["ipad_new_file"]);
    // The file that was never finished is not offered after the next answer.
    expect(await ipad.saveLogText("x")).toBeNull();
    expect(engine.asked).toHaveLength(1);
  });

  it("finishes one file before it begins the next", async () => {
    const ipad = await client();
    let finish: (() => void) | undefined;
    upstream.exportXml = async () => { await save({ defaultPath: "large.xml" }); await new Promise<void>((done) => { finish = done; }); return 7; };
    upstream.saveLogText = async () => { await save({ defaultPath: "small.txt" }); return true; };
    engine.answers = { ipad_new_file: "/tmp/1/file", ipad_hand_over: true };
    const both = Promise.all([ipad.exportXml(), ipad.saveLogText("x")]);
    await vi.waitFor(() => expect(finish).toBeDefined());
    finish?.();
    expect(await both).toEqual([7, true]);
    expect(engine.asked.map(([command, args]) => (args as { name?: string }).name ?? command)).toEqual(["large.xml", "ipad_hand_over", "small.txt", "ipad_hand_over"]);
  });
});
