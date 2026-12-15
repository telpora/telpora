import {
  BellIcon,
  CheckIcon,
  TrashIcon,
  XIcon,
} from "@phosphor-icons/react";
import {
  Badge,
  Button,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
  StatusDot,
  cn,
} from "@telpora/ui";
import { formatUnixMs } from "../lib/format";

export interface WorkbenchNotification {
  id: string;
  kind: "5xx" | "breakpoint" | "disconnect" | "error" | "info" | "success";
  title: string;
  body: string;
  targetId?: string;
  at: number;
  read: boolean;
  actions?: Array<{
    label: string;
    onClick: () => void;
  }>;
}

interface NotificationBellProps {
  items: WorkbenchNotification[];
  onSelect: (item: WorkbenchNotification) => void;
  onMarkAllRead: () => void;
  onClearAll: () => void;
  onDismiss: (id: string) => void;
}

function notificationStatus(kind: WorkbenchNotification["kind"]) {
  if (kind === "5xx" || kind === "error") return "error" as const;
  if (kind === "breakpoint" || kind === "disconnect") return "warning" as const;
  if (kind === "success") return "active" as const;
  return "info" as const;
}

export function NotificationBell({
  items,
  onSelect,
  onMarkAllRead,
  onClearAll,
  onDismiss,
}: NotificationBellProps) {
  const unread = items.filter((i) => !i.read).length;

  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <button
            type="button"
            title={unread > 0 ? `${unread} unread notification${unread === 1 ? "" : "s"}` : "Notifications"}
            aria-label="Notifications"
            className="relative flex size-7 items-center justify-center rounded-lg text-text-secondary transition-colors hover:bg-surface-hover hover:text-foreground"
          >
            <BellIcon size={15} weight={unread > 0 ? "duotone" : "regular"} />
            {unread > 0 ? (
              <span className="absolute top-1 right-1 size-1.5 rounded-full bg-brand-accent ring-2 ring-background" />
            ) : null}
          </button>
        }
      />
      <DropdownMenuContent
        align="end"
        sideOffset={8}
        className="w-[352px] overflow-hidden rounded-2xl p-0"
      >
        <div className="flex items-center justify-between border-b border-border-subtle px-4 py-3">
          <div className="flex items-center gap-2">
            <span className="text-[13px] font-semibold tracking-tight text-text-heading">
              Notifications
            </span>
            {unread > 0 ? (
              <Badge variant="secondary" className="font-mono text-[10.5px] tabular-nums">
                {unread} new
              </Badge>
            ) : null}
          </div>
          <div className="flex items-center gap-1">
            {unread > 0 ? (
              <Button size="icon-xs" variant="ghost" title="Mark all read" onClick={onMarkAllRead}>
                <CheckIcon className="size-3.5" />
              </Button>
            ) : null}
            {items.length > 0 ? (
              <Button size="icon-xs" variant="ghost" title="Clear all" onClick={onClearAll}>
                <TrashIcon className="size-3.5" />
              </Button>
            ) : null}
          </div>
        </div>

        <div className="max-h-[380px] divide-y divide-border-subtle overflow-y-auto">
          {items.length === 0 ? (
            <div className="px-5 py-9 text-center">
              <div className="mx-auto mb-2.5 flex size-9 items-center justify-center rounded-xl bg-surface-recessed text-text-muted">
                <BellIcon size={18} weight="duotone" />
              </div>
              <p className="text-xs font-medium text-text-heading">All caught up</p>
              <p className="mt-1 text-xs leading-relaxed text-text-secondary">
                Live 5xx spikes, paused breakpoints, and tunnel alerts appear here.
              </p>
            </div>
          ) : (
            items.map((item) => (
              <div
                key={item.id}
                className={cn(
                  "group relative px-4 py-3 transition-colors hover:bg-surface-hover",
                  item.read && "opacity-75",
                )}
              >
                <div className="flex items-start justify-between gap-2.5">
                  <button
                    type="button"
                    onClick={() => onSelect(item)}
                    className="min-w-0 flex-1 text-left"
                  >
                    <div className="flex items-center gap-2">
                      <StatusDot
                        status={notificationStatus(item.kind)}
                        ring={item.read}
                      />
                      <span className="truncate text-xs font-semibold text-text-heading">
                        {item.title}
                      </span>
                    </div>
                    <p className="mt-1 line-clamp-2 pl-3.5 text-xs leading-relaxed text-text-secondary">
                      {item.body}
                    </p>
                    <span className="mt-1.5 block pl-3.5 font-mono text-[10.5px] text-text-hint tabular-nums">
                      {formatUnixMs(item.at)}
                    </span>
                  </button>
                  <button
                    type="button"
                    aria-label="Dismiss"
                    onClick={() => onDismiss(item.id)}
                    className="flex size-6 shrink-0 items-center justify-center rounded-md text-text-muted opacity-0 transition-opacity hover:bg-surface-active hover:text-foreground group-hover:opacity-100"
                  >
                    <XIcon className="size-3.5" />
                  </button>
                </div>

                {item.actions && item.actions.length > 0 ? (
                  <div className="mt-2.5 flex flex-wrap gap-1.5 pl-3.5">
                    {item.actions.map((act) => (
                      <Button
                        key={act.label}
                        size="xs"
                        variant="outline"
                        onClick={act.onClick}
                      >
                        {act.label}
                      </Button>
                    ))}
                  </div>
                ) : null}
              </div>
            ))
          )}
        </div>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
