import { mergeProps } from "@base-ui/react/merge-props";
import { useRender } from "@base-ui/react/use-render";
import { useIsHydrated } from "@base-ui/utils/hydration";
import { useMergedRefs } from "@base-ui/utils/useMergedRefs";
import * as React from "react";
import * as ReactDOM from "react-dom";
import { cn } from "../lib/cn";
import { Button } from "./button";
import { useDirection } from "./direction";
import { Tooltip, TooltipContent, TooltipTrigger } from "./tooltip";

const ROOT_NAME = "ActionBar";
const GROUP_NAME = "ActionBarGroup";
const ITEM_NAME = "ActionBarItem";
const CLOSE_NAME = "ActionBarClose";
const SEPARATOR_NAME = "ActionBarSeparator";
const ITEM_SELECT = "actionbar.itemSelect";
const ENTRY_FOCUS = "actionbarFocusGroup.onEntryFocus";
const EVENT_OPTIONS = { bubbles: false, cancelable: true };

type Direction = "ltr" | "rtl";
type Orientation = "horizontal" | "vertical";

function useValueAsRef<T>(value: T) {
  const ref = React.useRef(value);
  React.useEffect(() => {
    ref.current = value;
  }, [value]);
  return ref;
}

function focusFirst(
  candidates: React.RefObject<HTMLElement | null>[],
  preventScroll = false,
) {
  const previouslyFocused = document.activeElement;
  for (const candidateRef of candidates) {
    const candidate = candidateRef.current;
    if (!candidate) continue;
    if (candidate === previouslyFocused) return;
    candidate.focus({ preventScroll });
    if (document.activeElement !== previouslyFocused) return;
  }
}

function wrapArray<T>(array: T[], startIndex: number) {
  return array.map<T>(
    (_, index) => array[(startIndex + index) % array.length] as T,
  );
}

function getDirectionAwareKey(key: string, dir?: Direction) {
  if (dir !== "rtl") return key;
  return key === "ArrowLeft"
    ? "ArrowRight"
    : key === "ArrowRight"
      ? "ArrowLeft"
      : key;
}

interface ItemData {
  id: string;
  ref: React.RefObject<HTMLButtonElement | null>;
  disabled: boolean;
}

interface ActionBarContextValue {
  onOpenChange?: (open: boolean) => void;
  dir: Direction;
  orientation: Orientation;
  loop: boolean;
}

const ActionBarContext = React.createContext<ActionBarContextValue | null>(
  null,
);

function useActionBarContext(consumerName: string) {
  const context = React.useContext(ActionBarContext);
  if (!context) {
    throw new Error(`\`${consumerName}\` must be used within \`${ROOT_NAME}\``);
  }
  return context;
}

interface FocusContextValue {
  tabStopId: string | null;
  onItemFocus: (tabStopId: string) => void;
  onItemShiftTab: () => void;
  onFocusableItemAdd: () => void;
  onFocusableItemRemove: () => void;
  onItemRegister: (item: ItemData) => void;
  onItemUnregister: (id: string) => void;
  getItems: () => ItemData[];
}

const FocusContext = React.createContext<FocusContextValue | null>(null);

function useFocusContext(consumerName: string) {
  const context = React.useContext(FocusContext);
  if (!context) {
    throw new Error(
      `\`${consumerName}\` must be used within \`${GROUP_NAME}\``,
    );
  }
  return context;
}

interface ActionBarProps extends useRender.ComponentProps<"div"> {
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  onEscapeKeyDown?: (event: KeyboardEvent) => void;
  align?: "start" | "center" | "end";
  alignOffset?: number;
  side?: "top" | "bottom";
  sideOffset?: number;
  portalContainer?: Element | DocumentFragment | null;
  dir?: Direction;
  orientation?: Orientation;
  loop?: boolean;
}

function ActionBar(props: ActionBarProps) {
  const {
    open = false,
    onOpenChange,
    onEscapeKeyDown,
    side = "bottom",
    alignOffset = 0,
    align = "center",
    sideOffset = 16,
    portalContainer: portalContainerProp,
    dir: dirProp,
    orientation = "horizontal",
    loop = true,
    className,
    style,
    ref,
    render,
    ...rootProps
  } = props;

  const mounted = useIsHydrated();
  const rootRef = React.useRef<HTMLDivElement>(null);
  const composedRef = useMergedRefs(ref, rootRef);

  const propsRef = useValueAsRef({
    onEscapeKeyDown,
    onOpenChange,
  });

  const contextDir = useDirection();
  const dir = (dirProp ?? contextDir) as Direction;

  React.useEffect(() => {
    if (!open) return;

    const ownerDocument = rootRef.current?.ownerDocument ?? document;

    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") {
        propsRef.current.onEscapeKeyDown?.(event);
        if (!event.defaultPrevented) {
          propsRef.current.onOpenChange?.(false);
        }
      }
    }

    ownerDocument.addEventListener("keydown", onKeyDown);
    return () => ownerDocument.removeEventListener("keydown", onKeyDown);
  }, [open, propsRef]);

  const contextValue = React.useMemo<ActionBarContextValue>(
    () => ({
      onOpenChange,
      dir,
      orientation,
      loop,
    }),
    [onOpenChange, dir, orientation, loop],
  );

  const element = useRender({
    defaultTagName: "div",
    render,
    state: {
      slot: "action-bar",
      side,
      align,
      orientation,
    },
    props: mergeProps<"div">(
      {
        role: "toolbar",
        "aria-orientation": orientation,
        dir,
        ref: composedRef,
        className: cn(
          "fixed z-50 rounded-xl bg-card text-card-foreground shadow-[var(--popover-shadow)] ring-1 ring-border outline-none",
          "animate-in duration-200 fade-in-0 zoom-in-95",
          "data-[side=bottom]:slide-in-from-bottom-4 data-[side=top]:slide-in-from-top-4",
          "motion-reduce:animate-none motion-reduce:transition-none",
          orientation === "horizontal"
            ? "flex flex-row items-center gap-2 px-2.5 py-1.5"
            : "flex flex-col items-start gap-2 px-1.5 py-2",
          className,
        ),
        style: {
          [side]: `${sideOffset}px`,
          ...(align === "center" && {
            left: "50%",
            translate: "-50% 0",
          }),
          ...(align === "start" && { left: `${alignOffset}px` }),
          ...(align === "end" && { right: `${alignOffset}px` }),
          ...style,
        },
      },
      rootProps,
    ),
  });

  const portalContainer =
    portalContainerProp ?? (mounted ? document.body : null);

  if (!portalContainer || !open) return null;

  return (
    <ActionBarContext.Provider value={contextValue}>
      {ReactDOM.createPortal(element, portalContainer)}
    </ActionBarContext.Provider>
  );
}

function ActionBarSelection({
  className,
  render,
  ...props
}: useRender.ComponentProps<"div">) {
  return useRender({
    defaultTagName: "div",
    render,
    state: { slot: "action-bar-selection" },
    props: mergeProps<"div">(
      {
        className: cn(
          "flex items-center gap-1.5 rounded-lg border border-border bg-surface-recessed px-2.5 py-1 text-xs font-medium tabular-nums",
          className,
        ),
      },
      props,
    ),
  });
}

function ActionBarGroup(props: useRender.ComponentProps<"div">) {
  const {
    onBlur: onBlurProp,
    onFocus: onFocusProp,
    onMouseDown: onMouseDownProp,
    className,
    render,
    ref,
    ...groupProps
  } = props;

  const [tabStopId, setTabStopId] = React.useState<string | null>(null);
  const [isTabbingBackOut, setIsTabbingBackOut] = React.useState(false);
  const [focusableItemCount, setFocusableItemCount] = React.useState(0);

  const groupRef = React.useRef<HTMLDivElement>(null);
  const composedRef = useMergedRefs(ref, groupRef);
  const isClickFocusRef = React.useRef(false);
  const itemsRef = React.useRef<Map<string, ItemData>>(new Map());

  const { dir, orientation } = useActionBarContext(GROUP_NAME);

  const onItemFocus = React.useCallback((id: string) => {
    setTabStopId(id);
  }, []);

  const onItemShiftTab = React.useCallback(() => {
    setIsTabbingBackOut(true);
  }, []);

  const onFocusableItemAdd = React.useCallback(() => {
    setFocusableItemCount((prev) => prev + 1);
  }, []);

  const onFocusableItemRemove = React.useCallback(() => {
    setFocusableItemCount((prev) => prev - 1);
  }, []);

  const onItemRegister = React.useCallback((item: ItemData) => {
    itemsRef.current.set(item.id, item);
  }, []);

  const onItemUnregister = React.useCallback((id: string) => {
    itemsRef.current.delete(id);
  }, []);

  const getItems = React.useCallback(() => {
    return Array.from(itemsRef.current.values())
      .filter((item) => item.ref.current)
      .sort((a, b) => {
        const elementA = a.ref.current;
        const elementB = b.ref.current;
        if (!elementA || !elementB) return 0;
        const position = elementA.compareDocumentPosition(elementB);
        if (position & Node.DOCUMENT_POSITION_FOLLOWING) return -1;
        if (position & Node.DOCUMENT_POSITION_PRECEDING) return 1;
        return 0;
      });
  }, []);

  const onBlur = React.useCallback(
    (event: React.FocusEvent<HTMLDivElement>) => {
      onBlurProp?.(event);
      if (event.defaultPrevented) return;
      setIsTabbingBackOut(false);
    },
    [onBlurProp],
  );

  const onFocus = React.useCallback(
    (event: React.FocusEvent<HTMLDivElement>) => {
      onFocusProp?.(event);
      if (event.defaultPrevented) return;

      const isKeyboardFocus = !isClickFocusRef.current;
      if (
        event.target === event.currentTarget &&
        isKeyboardFocus &&
        !isTabbingBackOut
      ) {
        const entryFocusEvent = new CustomEvent(ENTRY_FOCUS, EVENT_OPTIONS);
        event.currentTarget.dispatchEvent(entryFocusEvent);

        if (!entryFocusEvent.defaultPrevented) {
          const items = Array.from(itemsRef.current.values()).filter(
            (item) => !item.disabled,
          );
          const currentItem = items.find((item) => item.id === tabStopId);
          const candidateRefs = [currentItem, ...items]
            .filter((item): item is ItemData => item !== undefined)
            .map((item) => item.ref);
          focusFirst(candidateRefs, false);
        }
      }
      isClickFocusRef.current = false;
    },
    [onFocusProp, isTabbingBackOut, tabStopId],
  );

  const onMouseDown = React.useCallback(
    (event: React.MouseEvent<HTMLDivElement>) => {
      onMouseDownProp?.(event);
      if (event.defaultPrevented) return;
      isClickFocusRef.current = true;
    },
    [onMouseDownProp],
  );

  const focusContextValue = React.useMemo<FocusContextValue>(
    () => ({
      tabStopId,
      onItemFocus,
      onItemShiftTab,
      onFocusableItemAdd,
      onFocusableItemRemove,
      onItemRegister,
      onItemUnregister,
      getItems,
    }),
    [
      tabStopId,
      onItemFocus,
      onItemShiftTab,
      onFocusableItemAdd,
      onFocusableItemRemove,
      onItemRegister,
      onItemUnregister,
      getItems,
    ],
  );

  const element = useRender({
    defaultTagName: "div",
    render,
    state: {
      slot: "action-bar-group",
      orientation,
    },
    props: mergeProps<"div">(
      {
        role: "group",
        dir,
        tabIndex: isTabbingBackOut || focusableItemCount === 0 ? -1 : 0,
        ref: composedRef,
        className: cn(
          "flex gap-1.5 outline-none",
          orientation === "horizontal"
            ? "items-center"
            : "w-full flex-col items-start",
          className,
        ),
        onBlur,
        onFocus,
        onMouseDown,
      },
      groupProps,
    ),
  });

  return (
    <FocusContext.Provider value={focusContextValue}>
      {element}
    </FocusContext.Provider>
  );
}

interface ActionBarItemProps extends Omit<
  React.ComponentProps<typeof Button>,
  "onSelect"
> {
  onSelect?: (event: Event) => void;
}

function ActionBarItem(props: ActionBarItemProps) {
  const {
    onSelect,
    onClick: onClickProp,
    onFocus: onFocusProp,
    onKeyDown: onKeyDownProp,
    onMouseDown: onMouseDownProp,
    className,
    disabled,
    ref,
    ...itemProps
  } = props;

  const itemRef = React.useRef<HTMLButtonElement>(null);
  const composedRef = useMergedRefs(ref, itemRef);

  const { onOpenChange, dir, orientation, loop } =
    useActionBarContext(ITEM_NAME);
  const focusContext = useFocusContext(ITEM_NAME);

  const itemId = React.useId();
  const isTabStop = focusContext.tabStopId === itemId;

  React.useLayoutEffect(() => {
    focusContext.onItemRegister({
      id: itemId,
      ref: itemRef,
      disabled: !!disabled,
    });
    if (!disabled) focusContext.onFocusableItemAdd();

    return () => {
      focusContext.onItemUnregister(itemId);
      if (!disabled) focusContext.onFocusableItemRemove();
    };
  }, [focusContext, itemId, disabled]);

  const onClick = React.useCallback(
    (event: React.MouseEvent<HTMLButtonElement>) => {
      (onClickProp as ((e: React.MouseEvent<HTMLButtonElement>) => void) | undefined)?.(
        event,
      );
      if (event.defaultPrevented) return;

      const item = itemRef.current;
      if (!item) return;

      const itemSelectEvent = new CustomEvent(ITEM_SELECT, {
        bubbles: true,
        cancelable: true,
      });

      item.addEventListener(ITEM_SELECT, (ev) => onSelect?.(ev), {
        once: true,
      });
      item.dispatchEvent(itemSelectEvent);

      if (!itemSelectEvent.defaultPrevented) {
        onOpenChange?.(false);
      }
    },
    [onClickProp, onOpenChange, onSelect],
  );

  const onFocus = React.useCallback(
    (event: React.FocusEvent<HTMLButtonElement>) => {
      (onFocusProp as ((e: React.FocusEvent<HTMLButtonElement>) => void) | undefined)?.(
        event,
      );
      if (event.defaultPrevented) return;
      focusContext.onItemFocus(itemId);
    },
    [onFocusProp, focusContext, itemId],
  );

  const onKeyDown = React.useCallback(
    (event: React.KeyboardEvent<HTMLButtonElement>) => {
      (onKeyDownProp as ((e: React.KeyboardEvent<HTMLButtonElement>) => void) | undefined)?.(
        event,
      );
      if (event.defaultPrevented) return;

      if (event.key === "Tab" && event.shiftKey) {
        focusContext.onItemShiftTab();
        return;
      }

      if (event.target !== event.currentTarget) return;

      const key = getDirectionAwareKey(event.key, dir);
      const [prevKey, nextKey] =
        orientation === "horizontal"
          ? ["ArrowLeft", "ArrowRight"]
          : ["ArrowUp", "ArrowDown"];
      let focusIntent: "first" | "last" | "prev" | "next" | undefined;
      if (key === prevKey) focusIntent = "prev";
      else if (key === nextKey) focusIntent = "next";
      else if (key === "Home") focusIntent = "first";
      else if (key === "End") focusIntent = "last";

      if (!focusIntent) return;
      if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) {
        return;
      }
      event.preventDefault();

      const items = focusContext.getItems().filter((item) => !item.disabled);
      let candidateRefs = items.map((item) => item.ref);

      if (focusIntent === "last") {
        candidateRefs.reverse();
      } else if (focusIntent === "prev" || focusIntent === "next") {
        if (focusIntent === "prev") candidateRefs.reverse();
        const currentIndex = candidateRefs.findIndex(
          (candidateRef) => candidateRef.current === event.currentTarget,
        );
        candidateRefs = loop
          ? wrapArray(candidateRefs, currentIndex + 1)
          : candidateRefs.slice(currentIndex + 1);
      }

      queueMicrotask(() => focusFirst(candidateRefs));
    },
    [onKeyDownProp, focusContext, dir, orientation, loop],
  );

  const onMouseDown = React.useCallback(
    (event: React.MouseEvent<HTMLButtonElement>) => {
      (onMouseDownProp as ((e: React.MouseEvent<HTMLButtonElement>) => void) | undefined)?.(
        event,
      );
      if (event.defaultPrevented) return;
      if (disabled) {
        event.preventDefault();
      } else {
        focusContext.onItemFocus(itemId);
      }
    },
    [onMouseDownProp, focusContext, itemId, disabled],
  );

  return (
    <Button
      type="button"
      data-slot="action-bar-item"
      variant="secondary"
      size="sm"
      disabled={disabled}
      tabIndex={isTabStop ? 0 : -1}
      {...itemProps}
      className={cn(orientation === "vertical" && "w-full", className)}
      ref={composedRef}
      onClick={onClick}
      onFocus={onFocus}
      onKeyDown={onKeyDown}
      onMouseDown={onMouseDown}
    />
  );
}

function ActionBarClose({
  className,
  onClick,
  render,
  ...closeProps
}: useRender.ComponentProps<"button">) {
  const { onOpenChange } = useActionBarContext(CLOSE_NAME);

  const onCloseClick = React.useCallback(
    (event: React.MouseEvent<HTMLButtonElement>) => {
      onClick?.(event);
      if (event.defaultPrevented) return;
      onOpenChange?.(false);
    },
    [onOpenChange, onClick],
  );

  return useRender({
    defaultTagName: "button",
    render,
    state: { slot: "action-bar-close" },
    props: mergeProps<"button">(
      {
        type: "button",
        className: cn(
          "cursor-pointer rounded-xs opacity-70 outline-none hover:opacity-100 focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg]:size-3.5",
          className,
        ),
        onClick: onCloseClick,
      },
      closeProps,
    ),
  });
}

interface ActionBarSeparatorProps extends useRender.ComponentProps<"div"> {
  orientation?: Orientation;
}

function ActionBarSeparator({
  orientation: orientationProp,
  className,
  render,
  ...separatorProps
}: ActionBarSeparatorProps) {
  const context = useActionBarContext(SEPARATOR_NAME);
  const orientation = orientationProp ?? context.orientation;

  return useRender({
    defaultTagName: "div",
    render,
    state: { slot: "action-bar-separator", orientation },
    props: mergeProps<"div">(
      {
        role: "separator",
        "aria-orientation": orientation,
        "aria-hidden": true,
        className: cn(
          "bg-border in-data-[slot=action-bar-selection]:ml-0.5 in-data-[slot=action-bar-selection]:h-3.5 in-data-[slot=action-bar-selection]:w-px",
          orientation === "horizontal" ? "h-5 w-px" : "h-px w-full",
          className,
        ),
      },
      separatorProps,
    ),
  });
}

interface ActionBarTooltipItemProps extends React.ComponentProps<
  typeof ActionBarItem
> {
  label: string;
  icon: React.ReactNode;
}

function ActionBarTooltipItem({
  label,
  icon,
  ...props
}: ActionBarTooltipItemProps) {
  const [open, setOpen] = React.useState(false);
  const isFocusReturnRef = React.useRef(false);

  const onFocus = React.useCallback((event: React.FocusEvent) => {
    if (event.relatedTarget) return;
    isFocusReturnRef.current = true;
    queueMicrotask(() => {
      isFocusReturnRef.current = false;
    });
  }, []);

  const onOpenChange = React.useCallback((nextOpen: boolean) => {
    if (nextOpen && isFocusReturnRef.current) return;
    setOpen(nextOpen);
  }, []);

  return (
    <Tooltip open={open} onOpenChange={onOpenChange}>
      <TooltipTrigger
        render={
          <ActionBarItem aria-label={label} size="icon-sm" {...props} />
        }
        onFocus={onFocus}
      >
        {icon}
      </TooltipTrigger>
      <TooltipContent side="top">{label}</TooltipContent>
    </Tooltip>
  );
}

export {
  ActionBar,
  ActionBarClose,
  ActionBarGroup,
  ActionBarItem,
  type ActionBarProps,
  ActionBarSelection,
  ActionBarSeparator,
  ActionBarTooltipItem,
  type ActionBarTooltipItemProps,
};
