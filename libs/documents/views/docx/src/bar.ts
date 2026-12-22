import {
  Bar,
  type Choice,
  choiceRow,
  closePopover,
  colourRow,
  fieldPanel,
  fontRow,
  footOf,
  keys,
  LETTER_MARKS,
  type MarkKeys,
  type MenuEntry,
  marksOf,
  menuKey,
  openPanel,
  type PanelRow,
  panelKey,
  panelOf,
  pickerOf,
  redoKey,
  rule,
  type Swatch,
  segmentsOf,
  sizeGridOf,
  sizeStepper,
  swatchesOf,
  undoKey,
  wellOf,
} from "@documents/bar";
import { language, say } from "@documents/words";
import type { Editor } from "@tiptap/core";
import { redo, redoDepth, undo, undoDepth } from "@tiptap/pm/history";
import type { Node as ProseNode } from "@tiptap/pm/model";
import type { EditorState, Transaction } from "@tiptap/pm/state";
import {
  ALargeSmall,
  ArrowDown,
  ArrowDownToLine,
  ArrowLeftToLine,
  ArrowRightToLine,
  ArrowUp,
  ArrowUpToLine,
  Ban,
  Check,
  FileDiff,
  Link,
  LinkBroken,
  List,
  ListIndentDecrease,
  ListIndentIncrease,
  ListOrdered,
  Plus,
  RemoveFormatting,
  SeparatorHorizontal,
  Strikethrough,
  Subscript,
  Superscript,
  Table2,
  TextAlignCenter,
  TextAlignEnd,
  TextAlignJustify,
  TextAlignStart,
  Trash,
  X,
} from "lucide";
import type { Align, MarkName } from "./commands";
import * as commands from "./commands";
import type { DocxView } from "./styles";
import * as tables from "./tables";

const SIZES = [8, 9, 10, 10.5, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72];
const HIGHLIGHTS: readonly Swatch[] = [
  { value: null, label: say("No highlight"), icon: Ban },
  { value: "yellow", label: say("Yellow"), fill: "#FFFF00" },
  { value: "green", label: say("Bright green"), fill: "#00FF00" },
  { value: "cyan", label: say("Turquoise"), fill: "#00FFFF" },
  { value: "magenta", label: say("Pink"), fill: "#FF00FF" },
  { value: "lightGray", label: say("Gray"), fill: "#C0C0C0" },
];
const ALIGNS: readonly Choice<Align>[] = [
  {
    value: "left",
    label: say("Align left"),
    icon: TextAlignStart,
    shortcut: keys("L", { shift: true }),
  },
  {
    value: "center",
    label: say("Center"),
    icon: TextAlignCenter,
    shortcut: keys("E", { shift: true }),
  },
  {
    value: "right",
    label: say("Align right"),
    icon: TextAlignEnd,
    shortcut: keys("R", { shift: true }),
  },
  {
    value: "both",
    label: say("Justify"),
    icon: TextAlignJustify,
    shortcut: keys("J", { shift: true }),
  },
];
const EFFECTS: MarkKeys<MarkName> = [
  {
    name: "strike",
    label: say("Strikethrough"),
    icon: Strikethrough,
    shortcut: keys("X", { shift: true }),
  },
  { name: "superscript", label: say("Superscript"), icon: Superscript },
  { name: "subscript", label: say("Subscript"), icon: Subscript },
];
const LINES = [240, 276, 360, 480];
const SPACINGS: readonly Choice<string>[] = LINES.map((line) => ({
  value: String(line),
  label: new Intl.NumberFormat(language()).format(line / 240),
}));
const TABLE_COLUMNS = 8;
const TABLE_ROWS = 6;

function marksWell(editor: Editor, legend: string, marks: MarkKeys<MarkName>) {
  return marksOf(
    legend,
    marks,
    (mark) => editor.isActive(mark),
    (mark) => commands.toggleMark(editor, mark),
  );
}

function nameOf(name: string): string {
  return name.charAt(0).toUpperCase() + name.slice(1);
}

export class DocxBar {
  private readonly bar: Bar;
  private editor: Editor | undefined;
  private view: DocxView = { styles: null, numbering: null, page: null };
  private checked: ProseNode | undefined;
  private tracked = false;

  constructor(...end: { element: HTMLElement }[]) {
    this.bar = new Bar(say("Format"), ...end);
  }

  get element(): HTMLElement {
    return this.bar.element;
  }

  show(editor: Editor, view: DocxView, canEdit: boolean): void {
    this.editor = editor;
    this.view = view;
    if (!canEdit) {
      this.bar.show(null);
      return;
    }
    const back = undoKey(() => this.history(undo));
    const again = redoKey(() => this.history(redo), "narrow");
    const style = this.stylePicker("mid");
    const marks = marksWell(editor, say("Font style"), LETTER_MARKS);
    const align = segmentsOf(
      say("Alignment"),
      ALIGNS,
      (value) => commands.setAlign(editor, value),
      "wide",
    );
    const lists = this.listWell("wide");
    const text = panelKey({ label: say("Text"), icon: ALargeSmall, build: () => this.textPanel() });
    const insert = menuKey({
      label: say("Insert"),
      icon: Plus,
      entries: () => this.insertEntries(insert.element),
    });
    const table = menuKey({
      label: say("Table"),
      icon: Table2,
      entries: () => this.tableEntries(),
    });
    const changes = menuKey({
      label: say("Tracked changes"),
      icon: FileDiff,
      align: "end",
      entries: () => {
        const state = editor.state;
        const here = !commands.canDecide(state);
        return [
          {
            label: say("Previous change"),
            icon: ArrowUp,
            disabled: !commands.changeNear(state, false),
            run: () => commands.goToChange(editor, false),
          },
          {
            label: say("Next change"),
            icon: ArrowDown,
            disabled: !commands.changeNear(state, true),
            run: () => commands.goToChange(editor, true),
          },
          "separator",
          {
            label: say("Accept"),
            icon: Check,
            disabled: here,
            run: () => commands.decide(editor, true, false),
          },
          {
            label: say("Reject"),
            icon: X,
            disabled: here,
            run: () => commands.decide(editor, false, false),
          },
          "separator",
          { label: say("Accept all"), run: () => commands.decide(editor, true, true) },
          { label: say("Reject all"), run: () => commands.decide(editor, false, true) },
        ];
      },
    });
    const refresh = () => {
      const state = editor.state;
      const paragraph = commands.paragraphAt(state);
      back.show({ enabled: undoDepth(state) > 0 });
      again.show({ enabled: redoDepth(state) > 0 });
      style.refresh();
      marks.refresh();
      align.show(commands.alignOf(this.view, paragraph));
      lists.refresh();
      table.element.hidden = !tables.inTable(state);
      if (state.doc !== this.checked) {
        this.checked = state.doc;
        this.tracked = commands.hasChanges(state.doc);
      }
      changes.element.hidden = !this.tracked;
    };
    this.bar.show(
      [back, again, rule(), style, marks, align, lists, text, insert, table, changes],
      refresh,
    );
  }

  update(): void {
    this.bar.update();
  }

  private history(command: typeof undo): void {
    const view = this.editor?.view;
    if (view) command(view.state, view.dispatch);
  }

  private styleEntries(after: () => void): MenuEntry[] {
    const editor = this.editor;
    const styles = this.view.styles;
    if (!editor || !styles) return [];
    const current =
      (commands.paragraphAt(editor.state)?.attrs.style as string | null) ?? styles.defaultParagraph;
    const first = (id: string) => (id === styles.defaultParagraph ? 0 : 1);
    return Object.entries(styles.styles)
      .filter(
        ([id, look]) =>
          (look.kind ?? "paragraph") === "paragraph" && (look.quick || id === current),
      )
      .sort(
        ([left, leftLook], [right, rightLook]) =>
          first(left) - first(right) ||
          nameOf(leftLook.name ?? left).localeCompare(nameOf(rightLook.name ?? right), undefined, {
            numeric: true,
          }),
      )
      .map(([id, look]) => ({
        label: nameOf(look.name ?? id),
        checked: id === current,
        look: {
          fontWeight: look.bold ? "650" : "400",
          fontStyle: look.italic ? "italic" : "normal",
          fontSize: `${Math.min(Math.max(look.size ?? 11, 11), 18)}px`,
          ...(look.color ? { color: `#${look.color}` } : {}),
        },
        run: () => {
          commands.setStyle(editor, id);
          after();
        },
      }));
  }

  private stylePicker(fits?: "mid") {
    const picker = pickerOf({
      label: say("Style"),
      width: 148,
      fits,
      entries: () => this.styleEntries(refresh),
    });
    const refresh = () => {
      const editor = this.editor;
      const styles = this.view.styles;
      if (!editor || !styles) {
        picker.show(say("Style"), false);
        return;
      }
      const id =
        (commands.paragraphAt(editor.state)?.attrs.style as string | null) ??
        styles.defaultParagraph ??
        "";
      picker.show(nameOf(styles.styles[id]?.name ?? id ?? "Normal"));
    };
    refresh();
    return { element: picker.element, refresh };
  }

  private listWell(fits?: "wide") {
    const editor = this.editor;
    const { bullets, numbers } = commands.listsOf(this.view);
    const toggle = (list: string | null) => {
      if (!editor || !list) return;
      commands.toggleList(editor, list);
      refresh();
    };
    const well = wellOf(
      say("Lists"),
      [
        {
          label: say("Bullets"),
          icon: List,
          shortcut: keys("8", { shift: true }),
          press: () => toggle(bullets),
        },
        {
          label: say("Numbers"),
          icon: ListOrdered,
          shortcut: keys("7", { shift: true }),
          press: () => toggle(numbers),
        },
      ],
      fits,
    );
    const refresh = () => {
      const paragraph = editor ? commands.paragraphAt(editor.state) : null;
      const list = paragraph?.attrs.numId as string | null | undefined;
      well.show([
        { active: list != null && list === bullets, enabled: bullets !== null },
        { active: list != null && list === numbers, enabled: numbers !== null },
      ]);
    };
    refresh();
    return { element: well.element, refresh };
  }

  private textPanel(): HTMLElement {
    const editor = this.editor;
    if (!editor) return panelOf([]);
    const look = commands.textLook(editor.state);
    const rows: PanelRow[] = [];
    if (!this.bar.shows("mid")) rows.push([say("Style"), this.stylePicker().element]);
    rows.push(
      fontRow(
        () => commands.fontOf(this.view, editor.state),
        (font) => commands.setTextLook(editor, { font }),
      ),
    );
    const size = sizeStepper(
      SIZES,
      () => commands.sizeOf(this.view, editor.state),
      (points) => commands.setTextLook(editor, { size: String(Math.round(points * 2)) }),
    );
    rows.push([say("Size"), size.element]);
    rows.push(
      colourRow(look.color ? "#" + look.color : null, (color) =>
        commands.setTextLook(editor, { color: color?.slice(1) ?? null }),
      ),
    );
    rows.push([
      say("Highlight"),
      swatchesOf(say("Highlight"), HIGHLIGHTS, look.highlight ?? null, (highlight) =>
        commands.setTextLook(editor, { highlight }),
      ),
    ]);
    rows.push([say("Effects"), marksWell(editor, say("Effects"), EFFECTS).element]);
    if (!this.bar.shows("wide")) {
      const align = commands.alignOf(this.view, commands.paragraphAt(editor.state));
      rows.push(
        choiceRow(say("Alignment"), say("Alignment"), ALIGNS, align, (value) =>
          commands.setAlign(editor, value),
        ),
      );
      const lists = this.listWell();
      rows.push([say("Lists"), lists.element]);
    }
    const step = (by: 1 | -1) => () => {
      commands.indent(editor, this.view, by);
      showIndent();
    };
    const indent = wellOf(say("Indent"), [
      { label: say("Decrease indent"), icon: ListIndentDecrease, press: step(-1) },
      { label: say("Increase indent"), icon: ListIndentIncrease, press: step(1) },
    ]);
    const showIndent = () =>
      indent.show([
        { enabled: commands.canIndent(editor.state, this.view, -1) },
        { enabled: commands.canIndent(editor.state, this.view, 1) },
      ]);
    showIndent();
    rows.push([say("Indent"), indent.element]);
    rows.push(
      choiceRow(say("Spacing"), say("Spacing"), SPACINGS, commands.lineOf(editor.state), (line) =>
        commands.setLine(editor, line),
      ),
    );
    return panelOf(
      rows,
      footOf([
        {
          label: say("Clear formatting"),
          icon: RemoveFormatting,
          press: () => commands.clearLook(editor),
        },
      ]),
    );
  }

  private insertEntries(anchor: HTMLElement): MenuEntry[] {
    const editor = this.editor;
    if (!editor) return [];
    const link = commands.linkAt(editor.state);
    const linking: MenuEntry[] = link
      ? [
          {
            label: say("Edit link…"),
            icon: Link,
            run: () => openPanel(anchor, this.linkPanel(editor, link.href)),
          },
          {
            label: say("Remove link"),
            icon: LinkBroken,
            run: () => commands.dispatch(editor, commands.unlinked(editor.state)),
          },
        ]
      : [
          {
            label: say("Link…"),
            icon: Link,
            run: () => openPanel(anchor, this.linkPanel(editor, "")),
          },
        ];
    return [
      {
        label: say("Table"),
        icon: Table2,
        run: () => {
          const grid = sizeGridOf({
            label: say("Table size"),
            columns: TABLE_COLUMNS,
            rows: TABLE_ROWS,
            pick: (columns, rows) =>
              commands.dispatch(editor, tables.tableInserted(editor.state, columns, rows)),
          });
          openPanel(anchor, grid);
          if (!editor.view.hasFocus()) grid.querySelector("button")?.focus();
        },
      },
      ...linking,
      "separator",
      {
        label: say("Page break"),
        icon: SeparatorHorizontal,
        disabled: tables.inTable(editor.state),
        run: () => commands.dispatch(editor, commands.pageBroken(editor.state)),
      },
    ];
  }

  private linkPanel(editor: Editor, href: string): HTMLElement {
    return fieldPanel(say("Address"), href, (text) => {
      const address = commands.linkAddress(text);
      if (!address) return say("Type a web or e-mail address.");
      closePopover();
      commands.dispatch(editor, commands.linked(editor.state, address, text));
      return undefined;
    });
  }

  private tableEntries(): MenuEntry[] {
    const editor = this.editor;
    if (!editor) return [];
    const change = (made: (state: EditorState) => Transaction | null) => () =>
      commands.dispatch(editor, made(editor.state));
    return [
      {
        label: say("Insert row above"),
        icon: ArrowUpToLine,
        run: change((state) => tables.rowAdded(state, false)),
      },
      {
        label: say("Insert row below"),
        icon: ArrowDownToLine,
        run: change((state) => tables.rowAdded(state, true)),
      },
      {
        label: say("Insert column left"),
        icon: ArrowLeftToLine,
        run: change((state) => tables.columnAdded(state, false)),
      },
      {
        label: say("Insert column right"),
        icon: ArrowRightToLine,
        run: change((state) => tables.columnAdded(state, true)),
      },
      "separator",
      { label: say("Delete row"), icon: Trash, run: change(tables.rowRemoved) },
      { label: say("Delete column"), icon: Trash, run: change(tables.columnRemoved) },
      { label: say("Delete table"), icon: Trash, run: change(tables.tableRemoved) },
    ];
  }
}
