import { useCallback, useEffect, useState } from "react";
import { GlobeHemisphereWestIcon } from "@phosphor-icons/react";
import type { RegionInfo } from "@telpora/shared";
import {
  Badge,
  Button,
  Card,
  CardContent,
  EmptyState,
  PageHeader,
  StatusBadge,
} from "@telpora/ui";
import { ipc } from "../lib/ipc";

interface RegionsPageProps {
  activeProfileName?: string | null;
}

export function RegionsPage({ activeProfileName }: RegionsPageProps) {
  const [regions, setRegions] = useState<RegionInfo[]>([]);
  const [loading, setLoading] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setRegions(await ipc.listRegions(activeProfileName));
    } catch {
      setRegions([]);
    } finally {
      setLoading(false);
    }
  }, [activeProfileName]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <div className="space-y-6">
      <PageHeader
        title="Edge Regions"
        description="Available edge regions for your active Telpora Cloud profile."
        actions={
          <Button variant="outline" size="sm" disabled={loading} onClick={() => void load()}>
            {loading ? "Probing…" : "Refresh"}
          </Button>
        }
      />

      {regions.length === 0 ? (
        <Card>
          <CardContent className="py-12">
            <EmptyState
              icon={<GlobeHemisphereWestIcon className="size-7" />}
              title="No regions available"
              description="Switch to a connected Telpora Cloud profile to view edge regions."
            />
          </CardContent>
        </Card>
      ) : (
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
          {regions.map((r) => (
            <Card key={r.slug}>
              <CardContent className="space-y-2 p-4">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-sm font-semibold">{r.name}</span>
                  <StatusBadge
                    status={r.healthy ? "active" : "error"}
                    label={r.healthy ? "Healthy" : "Degraded"}
                  />
                </div>
                <div className="flex items-center gap-2">
                  <Badge variant="outline" className="font-mono text-[10px]">
                    {r.slug}
                  </Badge>
                  <span className="font-mono text-[11px] text-muted-foreground">
                    Load: {(r.load_factor * 100).toFixed(0)}%
                  </span>
                </div>
                <p className="truncate font-mono text-[11px] text-muted-foreground">
                  {r.ws_url}
                </p>
              </CardContent>
            </Card>
          ))}
        </div>
      )}
    </div>
  );
}
