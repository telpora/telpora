// Utility
export { cn } from "./lib/cn";
export { registerClipboardWriter, writeClipboardText } from "./lib/clipboard";

// Layer 1 simple leaf primitives (multi-part primitives stay encapsulated in Layer 2)
export { Button, buttonVariants } from "./primitives/button";
export { Badge, badgeVariants } from "./primitives/badge";
export { Input, inputVariants, type InputProps } from "./primitives/input";
export { Switch } from "./primitives/switch";
export {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "./primitives/card";
export {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuPortal,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "./primitives/dropdown-menu";
export { Separator } from "./primitives/separator";
export { Skeleton } from "./primitives/skeleton";
export { Tabs, TabsContent, TabsList, TabsTrigger, tabsListVariants } from "./primitives/tabs";
export {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "./primitives/tooltip";

// Notifications
export { Toaster, toast } from "sonner";

// Layer 2A: Form wrappers
export * from "./form/index";

// Layer 2B: Overlays
export * from "./overlay/index";

// Layer 2C: DataTable
export * from "./table/index";

// Layer 2D: Shell & branding
export * from "./shell/index";

// Layer 2E: Common display & feedback components
export * from "./common/index";
