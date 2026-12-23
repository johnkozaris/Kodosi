import type { ComponentProps } from "react";

import { cn } from "./cn";

const base =
  "relative inline-flex select-none items-center justify-center gap-2 whitespace-nowrap rounded-full font-medium " +
  "transition-[background-color,box-shadow,color,opacity,scale] duration-200 ease-out active:scale-[0.97] " +
  "disabled:pointer-events-none disabled:opacity-45 [&_svg]:shrink-0";

const variants = {
  primary: "bg-accent text-on-accent shadow-press hover:bg-accent-hover",
  secondary: "sheet text-ink hover:bg-lifted",
  ghost: "text-ink-muted hover:bg-well/70 hover:text-ink",
  danger: "bg-danger text-on-danger shadow-press hover:opacity-90",
};

const sizes = {
  sm: "h-8 px-3 text-footnote [&_svg]:size-4 pointer-coarse:h-11",
  md: "h-10 px-4 text-[14.5px] [&_svg]:size-[17px] pointer-coarse:h-11",
  lg: "h-11 px-5 text-[15px] [&_svg]:size-[18px]",
};

export function buttonClass(
  variant: keyof typeof variants,
  size: keyof typeof sizes,
  className?: string,
) {
  return cn(base, variants[variant], sizes[size], className);
}

/** A link when it has an address, else a button. */
export function Press({
  href,
  type = "submit",
  children,
  ...props
}: ComponentProps<"button"> & Pick<ComponentProps<"a">, "href" | "target" | "rel">) {
  return href ? (
    <a href={href} {...(props as ComponentProps<"a">)}>
      {children}
    </a>
  ) : (
    <button type={type} {...props}>
      {children}
    </button>
  );
}

/** The one button of a card. */
export function WideButton({
  variant = "primary",
  className,
  ...button
}: { variant?: "primary" | "danger" } & ComponentProps<"button">) {
  return (
    <button
      type="submit"
      {...button}
      className={buttonClass(variant, "lg", cn("w-full", className))}
    />
  );
}

/** Two answers to Keycloak. Neither has the focus, so that a stray key does not give one. */
export function YesOrNo({ yes, no }: Record<"yes" | "no", { id: string; children: string }>) {
  return (
    <>
      <button
        type="submit"
        name="cancel"
        value="true"
        className={buttonClass("ghost", "md")}
        {...no}
      />
      <button
        type="submit"
        name="accept"
        value="true"
        className={buttonClass("primary", "md", "px-6")}
        {...yes}
      />
    </>
  );
}
