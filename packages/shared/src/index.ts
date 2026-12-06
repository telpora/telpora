export type Edition = "server" | "cloud";

export interface Capabilities {
  edition: Edition;
  protocol_version: number;
  min_cli_version: string;
  recommended_cli_version: string;
  auth_methods: string[];
  features: Record<string, boolean>;
}
