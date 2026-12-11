// Navigation from a static page also reaches routes served by the previous web build.
import type { ComponentPropsWithRef, MouseEvent } from "react";

type LinkProps = ComponentPropsWithRef<"a"> & { onNavigate?: () => void };

export default function Link({ onClick, onNavigate, ...props }: LinkProps) {
  function follow(event: MouseEvent<HTMLAnchorElement>) {
    onClick?.(event);
    if (
      !event.defaultPrevented &&
      event.button === 0 &&
      !event.altKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.shiftKey &&
      (!props.target || props.target === "_self") &&
      props.download === undefined
    ) {
      onNavigate?.();
    }
  }

  return <a {...props} onClick={onNavigate ? follow : onClick} />;
}
