import "./styles.css";

import { createRoot } from "react-dom/client";

import { startAccount } from "./account/start";
import KcPage from "./login/KcPage";

const root = createRoot(document.getElementById("root") as HTMLElement);
const { kcContext } = window;

if (kcContext?.themeType === "login") root.render(<KcPage kcContext={kcContext} />);
else if (kcContext) root.render(startAccount(kcContext));
else if (import.meta.env.DEV)
  void import("./dev/gallery").then(({ Gallery }) => root.render(<Gallery />));
