// "Test This iPad": answers what no document says about iPadOS and USB sticks. The engine's half, which does the work on
// the stick, is src-tauri/src/mobile/trial.rs. The report names no stick and no song, so that it can be passed on.
import { getBackend } from "../ipc/client";
import { tauriInvoke } from "../ipc/invoke";
import { errorMessage } from "../lib/errorMessage";
import { chooseDrive } from "./drives";
import "./trial.css";

type Step = "facts" | "begin" | "write" | "small" | "big" | "database" | "gone" | "back" | "sleep" | "awake" | "end" | "check";
interface Answer { good: boolean; lines: string[]; run: number }
/** Kept while iPadOS may close the page. The test goes on from there when the page starts again (main.ts). */
interface Away { part: string; megabytes: number; since: number; run: number }
interface Part {
  id: string;
  title: string;
  about: string;
  run: (screen: Screen) => Promise<void>;
  /** What is left to do when the page was closed in the middle of it. */
  resume?: (screen: Screen, away: Away) => Promise<void>;
}

const REPORT = "ipad-test", AWAY = "ipad-test-away";
const report = JSON.parse(localStorage.getItem(REPORT) ?? "{}") as Record<string, string[]>;
/** The app's own number for this run of it. */
let run = 0;
const goAway = (part: string, megabytes = 0) => localStorage.setItem(AWAY, JSON.stringify({ part, megabytes, since: Date.now(), run } satisfies Away));

async function engine(step: Step, stick: string | null = null): Promise<Answer> {
  const answer = await (await tauriInvoke())<Answer>("ipad_trial", { step, stick });
  run = answer.run;
  return answer;
}

const element = <K extends keyof HTMLElementTagNameMap>(tag: K, text = ""): HTMLElementTagNameMap[K] => Object.assign(document.createElement(tag), { textContent: text });
const button = (text: string, action: () => void) => Object.assign(element("button", text), { type: "button", onclick: action });

class Stopped extends Error {}

/** What a part shows, and the lines it leaves in the report. */
class Screen {
  constructor(readonly part: Part, readonly box: HTMLElement) {}

  note(...lines: string[]): void {
    report[this.part.id] = [...(report[this.part.id] ?? []), ...lines];
    localStorage.setItem(REPORT, JSON.stringify(report));
    showReport();
  }

  /** Waits for a tap and gives the number of the button. */
  tap(words: string, ...labels: string[]): Promise<number> {
    return new Promise((resolve, reject) => {
      const stop = button("Stop This Part", () => reject(new Stopped()));
      stop.dataset.quiet = "";
      this.box.replaceChildren(element("h3", this.part.title), element("p", words), ...labels.map((label, at) => button(label, () => resolve(at))), stop);
    });
  }

  /** Shows a line and lets the page draw it. */
  show(words: string): Promise<unknown> {
    this.box.replaceChildren(element("h3", this.part.title), element("p", words));
    return new Promise((drawn) => { setTimeout(drawn, 30); });
  }

  async work(words: string, step: Step, stick?: string): Promise<Answer> {
    await this.show(words);
    const answer = await engine(step, stick);
    this.note(...answer.lines);
    return answer;
  }

  async ask(...questions: string[]): Promise<void> {
    for (const question of questions) {
      const answer = await this.tap(question, "Yes", "No", "Skip");
      this.note(`${question} ${["YES", "NO", "not tried"][answer] ?? ""}`);
    }
  }

  /** The person sees the stick's name here. The report does not hold it. */
  async stick(words: string): Promise<string> {
    for (;;) {
      const sticks = await (await getBackend()).listDevices();
      const chosen = sticks[await this.tap(words, ...sticks.map(({ name }) => `Use “${name}”`), "Choose USB Stick…")];
      if (chosen) return chosen.path;
      await chooseDrive();
      // They tell why a drive was not taken.
      await facts();
    }
  }

  async begin(words = "Plug in a USB stick that you do not need, and choose it. The test writes in a new folder of its own."): Promise<void> {
    const stick = await this.stick(words);
    await this.work("Making the test's folder…", "begin", stick);
  }

  async awake(): Promise<void> {
    localStorage.removeItem(AWAY);
    const { good } = await this.work("Looking at the stick…", "awake");
    if (!good) await this.begin("iPadOS had ended the app. Choose the same stick again, so that the test can tidy up on it.");
  }
}

const PARTS: readonly Part[] = [{
  id: "write", title: "Write on a USB stick",
  about: "Writes about 70 MB in a folder of its own, reads all of it back and deletes it.",
  run: async (screen) => {
    await screen.begin();
    await screen.work("Writing and renaming files…", "write");
    await screen.work("Writing 300 small files…", "small");
    await screen.work("Writing and reading a file of 64 MB…", "big");
    await screen.work("Writing a database…", "database");
  },
}, {
  id: "pull", title: "Pull the stick out",
  about: "What the app sees when a stick is gone, and whether it finds the stick again.",
  run: async (screen) => {
    await screen.begin();
    await screen.work("Writing files…", "write");
    await screen.tap("Pull the stick out now.", "It Is Out");
    await screen.work("Looking for the stick…", "gone");
    await screen.tap("Plug the same stick in again.", "It Is In Again");
    const { good } = await screen.work("Looking for the stick…", "back");
    if (good || (await screen.tap("The app did not find the stick by itself.", "Choose It Again", "Skip")) === 1) return;
    await chooseDrive();
    await screen.work("Looking for the stick…", "back");
  },
}, {
  id: "away", title: "Leave the app",
  about: "Whether iPadOS ends the app when it holds on to a stick while you use another app.",
  run: async (screen) => {
    await screen.begin();
    await screen.work("Holding on to the stick…", "sleep");
    goAway("away");
    await screen.tap("Go to the Home Screen now and use another app. Come back after two minutes.", "I Am Back");
    await screen.awake();
  },
  resume: async (screen, away) => {
    if (away.run === run) screen.note("the page: iPadOS had closed it, and it came back by itself");
    await screen.awake();
  },
}, {
  id: "page", title: "Fill the memory",
  about: "Takes memory until iPadOS closes the page. The screen may go black for a moment, and this test should come back by itself.",
  run: async (screen) => {
    const held: Uint8Array[] = [];
    while (held.length < 128) {
      goAway("page", held.length * 64);
      await screen.show(`${held.length * 64} MB…`);
      const block = new Uint8Array(64 << 20);
      // Memory counts only once something is written in it.
      for (let at = 0; at < block.length; at += 4096) block[at] = 1;
      held.push(block);
    }
    screen.note(`the page: held ${held.length * 64} MB and stayed open`);
  },
  resume: (screen, away) => {
    localStorage.removeItem(AWAY);
    const what = away.run === run ? "iPadOS closed the page" : "iPadOS ended the whole app";
    screen.note(`${what} at ${away.megabytes} MB, and it was back after ${Math.round((Date.now() - away.since) / 1000)} s`);
    return Promise.resolve();
  },
}, {
  id: "music", title: "Songs, sound and touch",
  about: "You need ten songs in the Files app.",
  run: (screen) => screen.ask(
    "Tap ☰ and Import Track, and choose ten songs. Are all ten in the list?",
    "Tap a song twice. Is it in the player?",
    "Tap Play. Do you hear the song?",
    "Switch on Silent Mode in Control Center. Do you still hear it?",
    "Start a timer of one minute in the Clock app. Come back and play a song until the timer rings, and stop the timer. Can you play the song again?",
    "Press and hold a song, then let go. Does its menu open?",
    "Press and hold a song, then drag it onto a playlist. Is it in the playlist?",
    "Look around. Can you reach all buttons, and read all texts?",
  ),
}, {
  id: "files", title: "Songs from a cloud drive",
  about: "You need a folder of songs in an app such as Google Drive that shows up in the Files app.",
  run: (screen) => screen.ask(
    "In the Files app, copy that folder to On My iPad. Is it there, with all its songs?",
    "Tap ☰ and Import Folder, and choose the folder on the iPad. Are its songs in the list?",
    "Tap ☰ and Import Folder. Can you choose the folder in the cloud drive itself?",
  ),
}, {
  id: "check", title: "Check a finished stick",
  about: "Reads every song on a stick that this app has written, to the end. It changes nothing.",
  run: async (screen) => {
    await screen.tap("Put some songs on a stick that you do not need: tap Sync, choose playlists and the stick, and start. Do not play from it in a club yet.", "It Is Finished");
    await screen.tap("Pull the stick out and plug it in again. Otherwise the check may read what the iPad still remembers.", "It Is In Again");
    const stick = await screen.stick("Which stick is it?");
    await screen.work("Reading every song…", "check", stick);
  },
}, {
  id: "link", title: "PRO DJ LINK",
  about: "You need the stand-in player on a Mac in the same network (docs/ipad/link-test.md).",
  run: async (screen) => {
    await screen.tap("Start the stand-in player on the Mac, and switch on LINK in this app.", "Both Are On");
    const seen = await (await getBackend()).linkPeers();
    screen.note(`devices that the app sees on LINK: ${seen.map(({ kind }) => kind).join(", ") || "none"}`);
    await screen.ask("Does the stand-in player say PASS for every check?");
  },
}];

let panel: HTMLElement | null = null;
let result = element("textarea");

function showReport(): void {
  const parts = [{ id: "ipad", title: "This iPad" }, ...PARTS].filter(({ id }) => report[id]?.length);
  result.value = parts.map(({ id, title }) => [title, ...(report[id] ?? []).map((line) => `- ${line}`)].join("\n")).join("\n\n");
}

async function start(part: Part, box: HTMLElement, away?: Away): Promise<void> {
  const screen = new Screen(part, box);
  if (!away) report[part.id] = [];
  try {
    await (away && part.resume ? part.resume(screen, away) : part.run(screen));
  } catch (error) {
    screen.note(error instanceof Stopped ? "stopped" : `STOPPED: ${errorMessage(error)}`);
  }
  localStorage.removeItem(AWAY);
  // However it went, nothing of the test stays on the stick.
  try {
    await screen.work("Tidying up…", "end");
  } catch (error) {
    screen.note(`the test's folder may still be on the stick: ${errorMessage(error)}`);
  }
  list(box);
}

function list(box: HTMLElement): void {
  box.replaceChildren(...PARTS.map((part) => {
    const entry = element("section");
    entry.append(button(`${report[part.id] ? "✓ " : ""}${part.title}`, () => void start(part, box)), element("p", part.about));
    return entry;
  }));
}

async function facts(): Promise<void> {
  const lines = [`app: ${await (await getBackend()).appVersion()}`, `page: ${innerWidth} × ${innerHeight}`];
  try {
    lines.push(...(await engine("facts")).lines);
  } catch (error) {
    lines.push(errorMessage(error));
  }
  report["ipad"] = lines;
  showReport();
}

export async function openTest(): Promise<void> {
  if (panel) { panel.hidden = false; return; }
  panel = element("aside");
  panel.dataset.ipadTest = "";
  const shown = panel, box = element("div");
  result = Object.assign(element("textarea"), { readOnly: true, rows: 12 });
  result.setAttribute("aria-label", "Report");
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(result.value);
    } catch {
      result.select();
      document.execCommand("copy");
    }
  };
  const head = element("header");
  head.append(element("h2", "Test This iPad"), button("Close", () => { shown.hidden = true; }));
  panel.append(head, box, element("h3", "Report"), result, button("Copy Report", () => void copy()));
  document.body.append(panel);
  list(box);
  await facts();
  const away = JSON.parse(localStorage.getItem(AWAY) ?? "null") as Away | null;
  const part = PARTS.find(({ id }) => id === away?.part);
  if (away && part) await start(part, box, away);
}
