import type { KcContext } from "../KcContext";

export type Page<Id extends KcContext["pageId"]> = {
  kcContext: Extract<KcContext, { pageId: Id }>;
};
