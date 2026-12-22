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
  rule,
  type Swatch,
  segmentsOf,
  sizeGridOf,
  sizeStepper,
  swatchesOf,
  wellOf,
} from "@documents/bar";
import { historyKeys } from "@documents/text";
import { language, say } from "@documents/words";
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
  type IconNode,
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
import type { Node as ProseNode } from "prosemirror-model";
import type { EditorView } from "prosemirror-view";
import type { Align, Edit, MarkName } from "./commands";
import * as commands from "./commands";
import type { DocxView } from "./styles";
import * as tables from "./tables";
import * as tracked from "./tracked";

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

function nameOf(name: string): string {
  return name.charAt(0).toUpperCase() + name.slice(1);
}

/** The bar of a Word text. */
export class DocxBar extends Bar {
  constructor(...end: { element: HTMLElement }[]) {
    super(say("Format"), ...end);
  }

  showFor(view: EditorView, design: DocxView): void {
    new Keys(this, view, design).show();
  }
}

class Keys {
  private readonly bar: Bar;
  private readonly view: EditorView;
  private readonly design: DocxView;

  constructor(bar: Bar, view: EditorView, design: DocxView) {
    this.bar = bar;
    this.view = view;
    this.design = design;
  }

  /** Makes a change, and gives the text the focus that a key of the bar may have taken. */
  private make(edit: Edit): void {
    const transaction = edit(this.view.state);
    if (transaction) this.view.dispatch(transaction);
    if (!this.view.hasFocus()) this.view.focus();
  }

  /** Makes a change that puts the caret somewhere else, and shows that place. */
  private place(edit: Edit): void {
    this.make((state) => edit(state)?.scrollIntoView() ?? null);
  }

  show(): void {
    const history = historyKeys(this.view, "narrow");
    const style = this.stylePicker("mid");
    const marks = this.marksWell(say("Font style"), LETTER_MARKS);
    const align = segmentsOf(
      say("Alignment"),
      ALIGNS,
      (value) => this.make(commands.setAlign(value)),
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
      entries: () => this.changeEntries(),
    });
    let checked: ProseNode | undefined;
    this.bar.show(
      [...history.keys, rule(), style, marks, align, lists, text, insert, table, changes],
      () => {
        const { state } = this.view;
        history.refresh();
        style.refresh();
        marks.refresh();
        align.show(commands.alignOf(this.design, commands.paragraphAt(state)));
        lists.refresh();
        table.element.hidden = !tables.inTable(state);
        if (state.doc !== checked) changes.element.hidden = !tracked.hasChanges(state.doc);
        checked = state.doc;
      },
    );
  }

  private marksWell(legend: string, marks: MarkKeys<MarkName>) {
    return marksOf(
      legend,
      marks,
      (mark) => commands.isMarked(this.view.state, mark),
      (mark) => this.make(commands.toggleMark(mark)),
    );
  }

  private changeEntries(): MenuEntry[] {
    const { state } = this.view;
    const none = !tracked.canDecide(state);
    const decide = (accept: boolean, all: boolean) => () => this.make(tracked.decide(accept, all));
    return [
      {
        label: say("Previous change"),
        icon: ArrowUp,
        disabled: !tracked.changeNear(state, false),
        run: () => this.make(tracked.selectChange(false)),
      },
      {
        label: say("Next change"),
        icon: ArrowDown,
        disabled: !tracked.changeNear(state, true),
        run: () => this.make(tracked.selectChange(true)),
      },
      "separator",
      { label: say("Accept"), icon: Check, disabled: none, run: decide(true, false) },
      { label: say("Reject"), icon: X, disabled: none, run: decide(false, false) },
      "separator",
      { label: say("Accept all"), run: decide(true, true) },
      { label: say("Reject all"), run: decide(false, true) },
    ];
  }

  private styleEntries(after: () => void): MenuEntry[] {
    const styles = this.design.styles;
    if (!styles) return [];
    const current = commands.paragraphAt(this.view.state)?.attrs.style ?? styles.defaultParagraph;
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
          this.make(commands.setStyle(id));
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
      const styles = this.design.styles;
      if (!styles) {
        picker.show(say("Style"), false);
        return;
      }
      const own = commands.paragraphAt(this.view.state)?.attrs.style;
      const id = own ?? styles.defaultParagraph ?? "";
      picker.show(nameOf(styles.styles[id]?.name ?? id));
    };
    refresh();
    return { element: picker.element, refresh };
  }

  private listWell(fits?: "wide") {
    const { bullets, numbers } = commands.listsOf(this.design);
    const toggle = (list: string | null) => () => {
      if (list) this.make(commands.toggleList(list));
      refresh();
    };
    const well = wellOf(
      say("Lists"),
      [
        {
          label: say("Bullets"),
          icon: List,
          shortcut: keys("8", { shift: true }),
          press: toggle(bullets),
        },
        {
          label: say("Numbers"),
          icon: ListOrdered,
          shortcut: keys("7", { shift: true }),
          press: toggle(numbers),
        },
      ],
      fits,
    );
    const refresh = () => {
      const list = commands.paragraphAt(this.view.state)?.attrs.numId;
      well.show(
        [bullets, numbers].map((known) => ({
          active: known !== null && list === known,
          enabled: known !== null,
        })),
      );
    };
    refresh();
    return { element: well.element, refresh };
  }

  private textPanel(): HTMLElement {
    const { view, design } = this;
    const look = commands.textLook(view.state);
    const rows: PanelRow[] = [];
    if (!this.bar.shows("mid")) rows.push([say("Style"), this.stylePicker().element]);
    const size = sizeStepper(
      SIZES,
      () => commands.sizeOf(design, view.state),
      (points) => this.make(commands.setTextLook({ size: String(Math.round(points * 2)) })),
    );
    rows.push(
      fontRow(
        () => commands.fontOf(design, view.state),
        (font) => this.make(commands.setTextLook({ font })),
      ),
      [say("Size"), size.element],
      colourRow(look.color ? "#" + look.color : null, (color) =>
        this.make(commands.setTextLook({ color: color?.slice(1) ?? null })),
      ),
      [
        say("Highlight"),
        swatchesOf(say("Highlight"), HIGHLIGHTS, look.highlight ?? null, (highlight) =>
          this.make(commands.setTextLook({ highlight })),
        ),
      ],
      [say("Effects"), this.marksWell(say("Effects"), EFFECTS).element],
    );
    if (!this.bar.shows("wide")) {
      const align = commands.alignOf(design, commands.paragraphAt(view.state));
      rows.push(
        choiceRow(say("Alignment"), say("Alignment"), ALIGNS, align, (value) =>
          this.make(commands.setAlign(value)),
        ),
        [say("Lists"), this.listWell().element],
      );
    }
    rows.push(
      [say("Indent"), this.indentWell()],
      choiceRow(say("Spacing"), say("Spacing"), SPACINGS, commands.lineOf(view.state), (line) =>
        this.make(commands.setLine(line)),
      ),
    );
    const clear = () => this.make(commands.clearLook);
    return panelOf(
      rows,
      footOf([{ label: say("Clear formatting"), icon: RemoveFormatting, press: clear }]),
    );
  }

  private indentWell(): HTMLElement {
    const step = (by: 1 | -1) => () => {
      this.make(commands.indent(this.design, by));
      refresh();
    };
    const well = wellOf(say("Indent"), [
      { label: say("Decrease indent"), icon: ListIndentDecrease, press: step(-1) },
      { label: say("Increase indent"), icon: ListIndentIncrease, press: step(1) },
    ]);
    const refresh = () =>
      well.show(
        ([-1, 1] as const).map((by) => ({
          enabled: commands.canIndent(this.view.state, this.design, by),
        })),
      );
    refresh();
    return well.element;
  }

  private insertEntries(anchor: HTMLElement): MenuEntry[] {
    const link = commands.linkAt(this.view.state);
    const linking = (href: string) => () => openPanel(anchor, this.linkPanel(href));
    const links: MenuEntry[] = link
      ? [
          { label: say("Edit link…"), icon: Link, run: linking(link.href) },
          {
            label: say("Remove link"),
            icon: LinkBroken,
            run: () => this.place(commands.unlinked),
          },
        ]
      : [{ label: say("Link…"), icon: Link, run: linking("") }];
    return [
      { label: say("Table"), icon: Table2, run: () => this.openSizes(anchor) },
      ...links,
      "separator",
      {
        label: say("Page break"),
        icon: SeparatorHorizontal,
        disabled: tables.inTable(this.view.state),
        run: () => this.place(commands.pageBroken),
      },
    ];
  }

  private openSizes(anchor: HTMLElement): void {
    const grid = sizeGridOf({
      label: say("Table size"),
      columns: TABLE_COLUMNS,
      rows: TABLE_ROWS,
      pick: (columns, rows) => this.place(tables.tableInserted(columns, rows)),
    });
    openPanel(anchor, grid);
    if (!this.view.hasFocus()) grid.querySelector("button")?.focus();
  }

  private linkPanel(href: string): HTMLElement {
    return fieldPanel(say("Address"), href, (text) => {
      const address = commands.linkAddress(text);
      if (!address) return say("Type a web or e-mail address.");
      closePopover();
      this.place(commands.linked(address, text));
      return undefined;
    });
  }

  private tableEntries(): MenuEntry[] {
    const entry = (label: string, icon: IconNode, edit: Edit) => ({
      label,
      icon,
      run: () => this.place(edit),
    });
    return [
      entry(say("Insert row above"), ArrowUpToLine, tables.rowAdded(false)),
      entry(say("Insert row below"), ArrowDownToLine, tables.rowAdded(true)),
      entry(say("Insert column left"), ArrowLeftToLine, tables.columnAdded(false)),
      entry(say("Insert column right"), ArrowRightToLine, tables.columnAdded(true)),
      "separator",
      entry(say("Delete row"), Trash, tables.rowRemoved),
      entry(say("Delete column"), Trash, tables.columnRemoved),
      entry(say("Delete table"), Trash, tables.tableRemoved),
    ];
  }
}
