import { type Area, Client, type Editor, type Pictures, type Pipe } from "@documents/client";
import { say, useLanguage } from "@documents/words";
import "./base.css";
import "./fonts.css";

type Kind = "docx" | "xlsx" | "pptx" | "pdf" | "text";

interface Preferences {
  pages?: boolean;
  dark?: boolean;
}

const DEFAULTS: Record<Kind, Required<Preferences>> = {
  docx: { pages: true, dark: false },
  xlsx: { pages: true, dark: true },
  pptx: { pages: true, dark: false },
  pdf: { pages: true, dark: false },
  text: { pages: false, dark: true },
};

type Theme = Record<string, string>;

interface Options {
  kind: Kind;
  /** The host accepts an ArrayBuffer for each frame. */
  binary?: boolean;
  theme?: Theme;
  preferences?: Preferences;
  language?: string;
  ready?(): void;
  /** What was typed before `leave` has reached the file, or there is no connection to it. */
  left?(): void;
  render?: boolean;
}

type FileEditor = Editor & Pictures & { selection(): string };
type EditorFactory = (element: HTMLElement, client: Client) => FileEditor;

async function factoryOf(kind: Kind): Promise<EditorFactory> {
  switch (kind) {
    case "docx":
      return (await import("@documents/docx")).createEditor;
    case "xlsx":
      return (await import("@documents/xlsx")).createEditor;
    case "pptx":
      return (await import("@documents/pptx")).createEditor;
    case "pdf":
      return (await import("@documents/pdf")).createEditor;
    case "text":
      return (await import("@documents/plain")).createEditor;
  }
}

function setPreferences(
  element: HTMLElement,
  options: Options,
  preferences: Preferences | undefined,
): void {
  if (options.render) return;
  const chosen = { ...DEFAULTS[options.kind], ...preferences };
  element.toggleAttribute("data-fit", !chosen.pages);
  element.toggleAttribute("data-dark-pages", chosen.dark);
}

function setTheme(element: HTMLElement, theme: Theme | undefined): void {
  if (theme?.motion === "reduce" && element.dataset.motion !== "reduce") {
    for (const animation of element.getAnimations({ subtree: true })) animation.cancel();
  }
  for (const [name, value] of Object.entries(theme ?? {})) {
    if (name === "scheme" || name === "motion") element.dataset[name] = value;
    else element.style.setProperty(`--${name}`, value);
  }
}

function hosted(options: Options, post: (frame: string | ArrayBuffer) => void) {
  const element = document.body.appendChild(document.createElement("div"));
  element.classList.add("document-view");
  if (options.render) element.dataset.render = "";
  else element.style.height = "100vh";
  setTheme(element, options.theme);
  setPreferences(element, options, options.preferences);
  const client = new Client(options.ready);
  let editor: FileEditor | undefined;
  let waitingPipe: Pipe | null | undefined;
  let receive: (frame: Uint8Array) => void = () => {};
  useLanguage(options.language)
    .catch(console.error)
    .then(() => factoryOf(options.kind))
    .then((factory) => {
      editor = factory(element, client);
      client.use(editor);
      if (waitingPipe) client.attach(waitingPipe);
      else if (waitingPipe === null) editor.status.away();
      waitingPipe = undefined;
    })
    .catch((error) => {
      console.error(error);
      const notice = document.createElement("div");
      notice.className = "document-closed";
      notice.setAttribute("role", "status");
      notice.textContent = say("The editor could not load. Close the file and open it again.");
      element.replaceChildren(notice);
      options.ready?.();
    });
  const leave = async () => {
    await editor?.leave?.();
    await client.settled();
    options.left?.();
  };
  return {
    deliver: (data: string | ArrayBuffer) =>
      void receive(typeof data === "string" ? Uint8Array.fromBase64(data) : new Uint8Array(data)),
    attach() {
      const pipe: Pipe = {
        send: (frame) => post(options.binary ? frame.buffer : frame.toBase64()),
        onMessage: (handler) => {
          receive = handler;
        },
      };
      if (editor) client.attach(pipe);
      else waitingPipe = pipe;
    },
    detach() {
      client.detach();
      if (editor) editor.status.away();
      else waitingPipe = null;
    },
    selection: () => editor?.selection() ?? "",
    /** Where the file begins, below the bar. */
    top: () => element.querySelector(".document-bar")?.getBoundingClientRect().bottom ?? 0,
    leave: () => leave().catch(console.error),
    restyle: (theme: Theme) => setTheme(element, theme),
    prefer: (preferences: Preferences) => setPreferences(element, options, preferences),
    pictures: () => editor?.pictures() ?? Promise.resolve(0),
    picture: (index: number): Promise<Area> =>
      editor?.picture(index) ?? Promise.reject(new Error("The file is not open.")),
  };
}

declare global {
  interface Window {
    documentView?: { hosted: typeof hosted };
  }
}

window.documentView = { hosted };
