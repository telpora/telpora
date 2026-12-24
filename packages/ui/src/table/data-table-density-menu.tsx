import { CheckIcon, RowsIcon } from "@phosphor-icons/react";
import { Button } from "../primitives/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "../primitives/dropdown-menu";
import type { DataTableDensity } from "./lib/types";

interface DataTableDensityMenuProps {
  density: DataTableDensity;
  onDensityChange: (density: DataTableDensity) => void;
  align?: "start" | "end";
}

const DENSITIES: Array<{ id: DataTableDensity; label: string }> = [
  { id: "compact", label: "Compact" },
  { id: "normal", label: "Normal" },
  { id: "comfortable", label: "Comfortable" },
];

export function DataTableDensityMenu({
  density,
  onDensityChange,
  align = "end",
}: DataTableDensityMenuProps) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            variant="outline"
            size="sm"
            className="font-normal capitalize"
            aria-label="Table density"
          />
        }
      >
        <RowsIcon className="size-3.5 text-text-muted" />
        <span>{density}</span>
      </DropdownMenuTrigger>
      <DropdownMenuContent align={align} className="w-36">
        {DENSITIES.map((item) => (
          <DropdownMenuItem
            key={item.id}
            onClick={() => onDensityChange(item.id)}
            className="justify-between"
          >
            <span>{item.label}</span>
            {density === item.id && <CheckIcon className="size-3.5 text-primary" />}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
