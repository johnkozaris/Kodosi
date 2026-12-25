import {
  type IDefinedNamesServiceParam,
  RemoveDefinedNameMutation,
  SetDefinedNameMutation,
} from "@univerjs/engine-formula";
import type { Sheet } from "./change";
import { WORKBOOK } from "./workbook";

/** What a formula can call some cells, a number or another formula: `Rate`. One of a sheet counts only there. */
export interface DefinedName {
  name: string;
  sheetNumber: number | null;
  text: string;
}

type Known = Record<string, IDefinedNamesServiceParam>;

/** The names as the library keeps them. Those that Excel makes for itself, as for printing, are not for formulas. */
export function namesOf(
  names: readonly DefinedName[],
  sheets: readonly Pick<Sheet, "id" | "number">[],
): Known {
  const known: Known = {};
  for (const { name, sheetNumber, text } of names) {
    if (name.startsWith("_xlnm.")) continue;
    const id = `${sheetNumber ?? ""} ${name}`;
    const sheet = sheets.find(({ number }) => number === sheetNumber)?.id;
    const localSheetId = sheet ?? "AllDefaultWorkbook";
    known[id] = { id, name, formulaOrRefString: text, localSheetId };
  }
  return known;
}

/** Tells the library what names mean something else now. It works out the formulas that use them. */
export function nameMutations(old: Known, now: Known) {
  const gone = Object.values(old).filter(({ id }) => !now[id]);
  const others = Object.values(now).filter(
    ({ id, formulaOrRefString }) => old[id]?.formulaOrRefString !== formulaOrRefString,
  );
  const mutation = (id: string) => (name: IDefinedNamesServiceParam) => ({
    id,
    params: { unitId: WORKBOOK, ...name },
  });
  return [
    ...gone.map(mutation(RemoveDefinedNameMutation.id)),
    ...others.map(mutation(SetDefinedNameMutation.id)),
  ];
}
