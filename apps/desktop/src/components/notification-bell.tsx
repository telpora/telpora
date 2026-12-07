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
            title="Notifications"
            aria-label="Notifications"
            className="relative flex size-7 items-center justify-center rounded-full text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
          >
            <BellIcon size={15} weight={unread > 0 ? "duotone" : "regular"} />
            {unread > 0 && (
              <span className="absolute top-1 right-1 size-1.5 rounded-full bg-brand-accent" />
            )}
          </button>
        }
      />
      <DropdownMenuContent align="end" sideOffset={8} className="w-[340px] p-0">
        <div className="flex items-center justify-between border-b border-border px-3.5 py-2.5">
          <div className="flex items-center gap-2">
            <span className="text-xs font-semibold text-foreground">Notifications</span>
            {unread > 0 && (
              <Badge variant="secondary" className="font-mono text-[10px]">
                {unread} new
              </Badge>
            )}
          </div>
          <div className="flex items-center gap-1">
            {unread > 0 && (
              <Button size="icon-xs" variant="ghost" title="Mark all read" onClick={onMarkAllRead}>
                <CheckIcon className="size-3.5" />
              </Button>
            )}
            {items.length > 0 && (
              <Button size="icon-xs" variant="ghost" title="Clear all" onClick={onClearAll}>
                <TrashIcon className="size-3.5" />
              </Button>
            )}
          </div>
        </div>

        <div className="max-h-[360px] divide-y divide-border/70 overflow-y-auto">
          {items.length === 0 ? (
            <div className="px-4 py-8 text-center">
              <p className="text-xs font-medium text-foreground">All caught up</p>
              <p className="mt-1 text-[11px] text-muted-foreground">
                Live 5xx errors, paused breakpoints, and tunnel alerts appear here.
              </p>
            </div>
          ) : (
            items.map((item) => (
              <div
                key={item.id}
                className={`group relative px-3.5 py-2.5 transition-colors hover:bg-accent/50 ${
                  item.read ? "opacity-75" : ""
                }`}
              >
                <div className="flex items-start justify-between gap-2">
                  <button
                    type="button"
                    onClick={() => onSelect(item)}
                    className="min-w-0 flex-1 text-left"
                  >
                    <div className="flex items-center gap-1.5">
                      {!item.read && (
                        <span className="size-1.5 shrink-0 rounded-full bg-brand-accent" />
                      )}
                      <span className="truncate text-xs font-semibold text-foreground">
                        {item.title}
                      </span>
                    </div>
                    <p className="mt-0.5 line-clamp-2 text-[11px] text-muted-foreground">
                      {item.body}
                    </p>
                    <span className="mt-1 block font-mono text-[10px] text-muted-foreground/70">
                      {formatUnixMs(item.at)}
                    </span>
                  </button>
                  <button
                    type="button"
                    aria-label="Dismiss"
                    onClick={() => onDismiss(item.id)}
                    className="rounded p-0.5 text-muted-foreground opacity-0 transition-opacity hover:text-foreground group-hover:opacity-100"
                  >
                    <XIcon className="size-3" />
                  </button>
                </div>

                {item.actions && item.actions.length > 0 && (
                  <div className="mt-2 flex flex-wrap gap-1.5">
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
                )}
              </div>
            ))
          )}
        </div>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
