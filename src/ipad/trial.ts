// "Test This iPad": answers what no document says about iPadOS and USB sticks. The engine's half, which does the work on
// the stick, is src-tauri/src/mobile/trial.rs. The report names no stick and no song, so that it can be passed on.
import { getBackend } from "../ipc/client";
import { tauriInvoke } from "../ipc/invoke";
import { errorMessage } from "../lib/errorMessage";
import { isExportActive } from "../lib/exportProgress";
import { chooseDrive } from "./drives";
import "./trial.css";

type Step = "facts" | "begin" | "write" | "small" | "big" | "database" | "gone" | "back" | "sleep" | "awake" | "end" | "check";
interface Answer { good: boolean; lines: string[]; run: number }
/** Kept while a part runs. iPadOS may close the page or end the app in the middle of it, and main.ts opens the test again. */
interface Mark { part: string; doing: string; since: number; run: number; onStick: boolean; asleep: boolean; megabytes: number }
interface Part {
  id: string;
  title: string;
  about: string;
  run: (screen: Screen) => Promise<void>;
  /** What comes after such an end. "again": the part runs once more, without the questions that have an answer. */
  resume?: "again" | ((screen: Screen, mark: Mark) => Promise<void>);
}

const REPORT = "ipad-test", MARK = "ipad-test-away", FINISHED = "finished";
const report = JSON.parse(localStorage.getItem(REPORT) ?? "{}") as Record<string, string[]>;
/** The app's own number for this run of it. */
let run = 0;

async function engine(step: Step, stick: string | null = null): Promise<Answer> {
  const answer = await (await tauriInvoke())<Answer>("ipad_trial", { step, stick });
  run = answer.run;
  return answer;
}

const element = <K extends keyof HTMLElementTagNameMap>(tag: K, text = ""): HTMLElementTagNameMap[K] => Object.assign(document.createElement(tag), { textContent: text });
const button = (text: string, action: () => void) => Object.assign(element("button", text), { type: "button", onclick: action });
const secondsSince = (time: number) => Math.round((Date.now() - time) / 1000);

/** Ends a part. Its message is the last line of the part. */
class Stopped extends Error {}

/** What a part shows, and the lines it leaves in the report. */
class Screen {
  readonly #mark: Mark;
  constructor(readonly part: Part, readonly box: HTMLElement, mark?: Mark) {
    this.#mark = { part: part.id, doing: "", since: 0, run, onStick: false, asleep: false, megabytes: 0, ...mark };
  }

  remember(change: Partial<Mark>): void {
    Object.assign(this.#mark, { since: Date.now(), run }, change);
    localStorage.setItem(MARK, JSON.stringify(this.#mark));
  }

  get lines(): string[] { return report[this.part.id] ?? []; }
  set lines(lines: string[]) {
    report[this.part.id] = lines;
    localStorage.setItem(REPORT, JSON.stringify(report));
    showReport();
  }
  note(...lines: string[]): void { this.lines = [...this.lines, ...lines]; }

  /** Shows a line, and lets the page draw it. */
  say(words: string): Promise<unknown> {
    this.remember({ doing: words });
    this.box.replaceChildren(element("h3", this.part.title), element("p", words));
    return new Promise((drawn) => { setTimeout(drawn, 30); });
  }

  /** Waits for a tap and gives the number of the button. */
  tap(words: string, ...labels: string[]): Promise<number> {
    void this.say(words);
    return new Promise((resolve, reject) => {
      const stop = button("Stop This Part", () => reject(new Stopped("stopped")));
      stop.dataset.quiet = "";
      for (const each of [...labels.map((label, at) => button(label, () => resolve(at))), stop]) {
        // Otherwise the second tap of a double tap answers the next question, too.
        each.disabled = true;
        setTimeout(() => { each.disabled = false; }, 400);
        this.box.append(each);
      }
    });
  }

  async work(words: string, step: Step, stick?: string): Promise<Answer> {
    const before = this.lines, start = Date.now();
    const stopped = this.tap(words) as Promise<never>;
    // Stays when the step hangs or iPadOS ends the app.
    this.note(`${words} NO ANSWER`);
    try {
      const answer = await Promise.race([engine(step, stick), stopped]);
      this.lines = [...before, ...answer.lines];
      return answer;
    } catch (error) {
      const byHand = error instanceof Stopped;
      this.lines = [...before, `${words} ${byHand ? `NO ANSWER after ${secondsSince(start)} s` : errorMessage(error)}`];
      throw byHand ? error : new Stopped("STOPPED by this error");
    }
  }

  async ask(...questions: string[]): Promise<void> {
    for (const question of questions) {
      if (this.lines.some((line) => line.startsWith(question))) continue;
      const answer = await this.tap(question, "Yes", "No", "Skip");
      this.note(`${question} ${["YES", "NO", "not tried"][answer] ?? ""}`);
    }
  }

  /** Apple's dialog. */
  async choose(): Promise<void> {
    const why = await chooseDrive();
    if (why) this.note(`choosing a stick: ${why}`);
  }

  /** Nobody may pull a stick out, or send the app away, while a sync runs in the background. */
  async noSync(): Promise<void> {
    while ((await (await getBackend()).exportProgress()).some(isExportActive)) {
      await this.tap("The app is still writing on a stick. Wait until that has finished.", "It Has Finished");
    }
  }

  /** The person sees the stick's name here. The report does not hold it. */
  async stick(words: string): Promise<string> {
    for (;;) {
      await this.noSync();
      const sticks = await (await getBackend()).listDevices();
      const chosen = sticks[await this.tap(words, ...sticks.map(({ name }) => `Use “${name}”`), "Choose USB Stick…")];
      if (chosen) return chosen.path;
      await this.choose();
    }
  }

  async begin(words = "Plug in a USB stick that you do not need, and choose it. The test writes in a new folder of its own."): Promise<void> {
    const stick = await this.stick(words);
    this.remember({ onStick: true });
    await this.work("Making the test's folder…", "begin", stick);
  }

  /** Nothing of the test stays on the stick, however it went. */
  async tidyUp(): Promise<void> {
    if (!this.#mark.onStick) return;
    try {
      await this.work("Tidying up…", "end");
    } catch {
      this.note("the test's folder may still be on the stick, and the next test on the same stick deletes it");
    }
  }

  /** The page was closed in the middle of the part, or the whole app. */
  async goOn(mark: Mark): Promise<void> {
    const ended = mark.run !== run;
    this.note(`${ended ? "THE APP HAD ENDED" : "iPadOS had closed the page"} while it said: ${mark.doing}`);
    if (this.part.resume === "again") return this.part.run(this);
    if (ended && mark.onStick) await this.begin("The app had ended in the middle of this part. Choose the same stick again, so that the test can tidy up on it.");
    throw new Stopped("not finished");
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
  about: "What the app sees when a stick is gone, and whether it finds the stick again with all that was on it.",
  run: async (screen) => {
    await screen.begin();
    await screen.work("Writing files…", "write");
    await screen.work("Writing a file of 64 MB…", "big");
    await screen.tap("Pull the stick out now.", "It Is Out");
    await screen.work("Looking for the stick…", "gone");
    await screen.tap("Plug the same stick in again.", "It Is In Again");
    const { good } = await screen.work("Looking for the stick, and reading what is on it…", "back");
    if (good || (await screen.tap("The app did not find the stick by itself.", "Choose It Again", "Skip")) === 1) return;
    await screen.choose();
    await screen.work("Looking for the stick, and reading what is on it…", "back");
  },
}, {
  id: "away", title: "Leave the app",
  about: "Whether iPadOS ends the app when it holds on to a stick while you use another app.",
  run: async (screen) => {
    await screen.begin();
    await screen.work("Holding on to the stick…", "sleep");
    screen.remember({ asleep: true });
    await screen.tap("Go to the Home Screen now and use another app. Come back after two minutes.", "I Am Back");
    await screen.work("Looking at the stick…", "awake");
  },
  resume: async (screen, mark) => {
    if (!mark.asleep) return screen.goOn(mark);
    const ended = mark.run !== run;
    if (!ended) screen.note("the page: iPadOS had closed it, and it came back by itself");
    await screen.work("Looking at the stick…", "awake");
    if (ended) await screen.begin("iPadOS had ended the app. Choose the same stick again, so that the test can tidy up on it.");
  },
}, {
  id: "page", title: "Fill the memory",
  about: "Takes memory until iPadOS closes the page. The screen may go black for a moment, and this test should come back by itself.",
  run: async (screen) => {
    // The whole app may end.
    await screen.noSync();
    const held: Uint8Array[] = [];
    while (held.length < 128) {
      screen.remember({ megabytes: held.length * 64 });
      await screen.say(`${held.length * 64} MB…`);
      const block = new Uint8Array(64 << 20);
      // Memory counts only once something is written in it.
      for (let at = 0; at < block.length; at += 4096) block[at] = 1;
      held.push(block);
    }
    screen.note(`the page: held ${held.length * 64} MB and stayed open`);
  },
  resume: (screen, mark) => {
    const what = mark.run === run ? "iPadOS closed the page" : "iPadOS ended the whole app";
    screen.note(`${what} at ${mark.megabytes} MB, and it was back after ${secondsSince(mark.since)} s`);
    return Promise.resolve();
  },
}, {
  id: "music", title: "Songs, sound and touch",
  about: "You need ten songs in the Files app.",
  run: (screen) => screen.ask(
    "Tap ☰ and Import Track, and choose ten songs. Are all ten in the list?",
    "The app now analyzes the songs. Does every song get a waveform in the column Preview?",
    "Tap a song twice. Is it in the player?",
    "Switch off Silent Mode in Control Center, and tap Play. Do you hear the song?",
    "Start a timer of one minute in the Clock app, come back, and play a song until the timer rings. Stop the timer. Can you play the song again, perhaps after a second tap on Play?",
    "Tap Hide first. Press and hold a song, then let go. Does its menu open?",
    "Press and hold “Playlists” on the left, and tap Create New Playlist. Can you type its name, perhaps after a tap on it?",
    "Tap Hide first. Press and hold a song, then drag it onto the playlist. Is it in the playlist?",
    "Tap Hide first, and look around. Can you reach all buttons, and read all texts?",
  ),
  resume: "again",
}, {
  id: "files", title: "Songs from a cloud drive",
  about: "You need a folder of songs in an app such as Google Drive that shows up in the Files app.",
  run: (screen) => screen.ask(
    "In the Files app, copy that folder to On My iPad. Is it there, with all its songs?",
    "Tap ☰ and Import Folder, and choose the folder on the iPad. Are its songs in the list?",
    "Tap ☰ and Import Folder. Can you choose the folder in the cloud drive itself?",
  ),
  resume: "again",
}, {
  id: "check", title: "Check a finished stick",
  about: "Reads every song on a stick that this app has written, to the end. It changes nothing.",
  run: async (screen) => {
    await screen.tap("Put a playlist on a stick that you do not need. The songs should have their waveforms before that. Tap Sync, choose the playlist and the stick, start, and stay in the app until the sync has finished. Do not play from this stick in a club yet.", "It Is Finished");
    await screen.noSync();
    await screen.tap("Pull the stick out and plug it in again. Otherwise the check may read what the iPad still remembers.", "It Is In Again");
    const stick = await screen.stick("Which stick is it?");
    await screen.work("Reading every song…", "check", stick);
  },
  resume: "again",
}, {
  id: "link", title: "PRO DJ LINK",
  about: "You need the stand-in player on a Mac in the same network (docs/ipad/link-test.md).",
  run: async (screen) => {
    await screen.tap("Start the stand-in player on the Mac. Then open ☰ > Preferences > PRO DJ LINK in this app, and tap Connect to PRO DJ LINK.", "Both Are On");
    const seen = await (await getBackend()).linkPeers();
    screen.note(`devices that the app sees on LINK: ${seen.map(({ kind }) => kind).join(", ") || "none"}`);
    await screen.ask("Does the stand-in player say PASS for every check?");
  },
  resume: "again",
}];

let result = element("textarea"), shown: ((on: boolean) => void) | null = null;
/** While a part runs, the panel can make room for what the part asks about, and a small button brings it back. */
let running = false;
const hide = button("Close", () => shown?.(false));

function showReport(): void {
  const parts = [{ id: "ipad", title: "This iPad" }, ...PARTS].filter(({ id }) => report[id]?.length);
  result.value = parts.map(({ id, title }) => [title, ...(report[id] ?? []).map((line) => `- ${line}`)].join("\n")).join("\n\n");
}

async function start(part: Part, box: HTMLElement, mark?: Mark): Promise<void> {
  // At once, so that no second tap starts it twice.
  box.replaceChildren();
  running = true;
  hide.textContent = "Hide";
  const screen = new Screen(part, box, mark);
  if (!mark) screen.lines = [];
  let last = FINISHED;
  try {
    if (!mark) await part.run(screen);
    else await (typeof part.resume === "function" ? part.resume(screen, mark) : screen.goOn(mark));
  } catch (error) {
    last = error instanceof Stopped ? error.message : `STOPPED: ${errorMessage(error)}`;
  }
  await screen.tidyUp();
  screen.note(last);
  localStorage.removeItem(MARK);
  running = false;
  hide.textContent = "Close";
  list(box);
}

function list(box: HTMLElement): void {
  box.replaceChildren(...PARTS.map((part) => {
    const entry = element("section");
    entry.append(button(`${report[part.id]?.at(-1) === FINISHED ? "✓ " : ""}${part.title}`, () => void start(part, box)), element("p", part.about));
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
  if (shown) { shown(true); return; }
  const panel = element("aside"), box = element("div"), head = element("header");
  panel.dataset.ipadTest = "";
  const tab = button("Show the Test", () => shown?.(true));
  tab.id = "ipad-test-tab";
  shown = (on) => { panel.hidden = !on; tab.hidden = on || !running; };
  shown(true);
  result = Object.assign(element("textarea"), { readOnly: true, rows: 12 });
  result.setAttribute("aria-label", "Report");
  const copy = button("Copy Report", () => {
    const done = () => { copy.textContent = "Copied"; setTimeout(() => { copy.textContent = "Copy Report"; }, 2000); };
    navigator.clipboard.writeText(result.value).then(done, () => { result.select(); if (document.execCommand("copy")) done(); });
  });
  head.append(element("h2", "Test This iPad"), hide);
  panel.append(head, box, element("h3", "Report"), result, copy);
  document.body.append(panel, tab);
  const mark = JSON.parse(localStorage.getItem(MARK) ?? "null") as Mark | null;
  const part = PARTS.find(({ id }) => id === mark?.part);
  if (!part) list(box);
  await facts();
  if (mark && part) await start(part, box, mark);
}
