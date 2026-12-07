import { useCallback, useEffect, useState } from "react";
import { ArrowCounterClockwiseIcon, TrayIcon } from "@phosphor-icons/react";
import {
  Badge,
  Button,
  Card,
  CardContent,
  EmptyState,
  PageHeader,
  toast,
} from "@telpora/ui";
import { extractArray } from "../lib/format";
import { ipc } from "../lib/ipc";

interface InboxPageProps {
  activeProfileName?: string | null;
}

export function InboxPage({ activeProfileName }: InboxPageProps) {
  const [items, setItems] = useState<Array<Record<string, unknown>>>([]);
  const [loading, setLoading] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await ipc.listInbox(50, activeProfileName);
      setItems(extractArray(res));
    } catch {
      setItems([]);
    } finally {
      setLoading(false);
    }
  }, [activeProfileName]);

  useEffect(() => {
    void load();
  }, [load]);

  const handleReplay = async (id: string) => {
    try {
      await ipc.replayInbox(id, activeProfileName);
      toast.success("Replayed queued webhook delivery");
      await load();
    } catch (err) {
      toast.error(String(err));
    }
  };

  return (
    <div className="space-y-6">
      <PageHeader
        title="Offline Webhook Inbox"
        description="Webhooks queued by Telpora Cloud while your local tunnel was offline. Replay them safely once reconnected."
        actions={
          <Button variant="outline" size="sm" disabled={loading} onClick={() => void load()}>
            Refresh
          </Button>
        }
      />

      {items.length === 0 ? (
        <Card>
          <CardContent className="py-12">
            <EmptyState
              icon={<TrayIcon className="size-7" />}
              title="Offline inbox is empty"
              description="Queued Cloud webhook deliveries appear here automatically when your laptop sleeps or disconnects."
            />
          </CardContent>
        </Card>
      ) : (
        <Card>
          <CardContent className="divide-y divide-border p-0">
            {items.map((item, i) => {
              const id = String(item.id ?? i);
              return (
                <div key={id} className="flex items-center justify-between gap-3 px-4 py-3">
                  <div className="min-w-0 space-y-1">
                    <div className="flex items-center gap-2 font-mono text-xs">
                      <Badge variant="outline">{String(item.method ?? "POST")}</Badge>
                      <span className="truncate font-medium text-foreground">
                        {String(item.path ?? "/")}
                      </span>
                      {item.provider ? (
                        <Badge variant="secondary">{String(item.provider)}</Badge>
                      ) : null}
                    </div>
                    <p className="font-mono text-[11px] text-muted-foreground">
                      ID: {id} · {String(item.created_at ?? "")}
                    </p>
                  </div>
                  <Button size="sm" variant="outline" onClick={() => void handleReplay(id)}>
                    <ArrowCounterClockwiseIcon className="size-3.5" />
                    Replay
                  </Button>
                </div>
              );
            })}
          </CardContent>
        </Card>
      )}
    </div>
  );
}
