import { TagInput, type TagInputProps } from "./tag-input";

const IPV4_CIDR =
  /^(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)(?:\/(?:3[0-2]|[12]?\d))?$/;
const IPV6_CIDR = /^[0-9a-fA-F:]+(?:\/(?:12[0-8]|1[01]\d|[1-9]?\d))?$/;

export function isValidCidr(entry: string): boolean {
  if (IPV4_CIDR.test(entry)) return true;
  return entry.includes(":") && IPV6_CIDR.test(entry);
}

export type CidrInputProps = Omit<TagInputProps, "validate" | "mono">;

export function CidrInput({
  placeholder = "203.0.113.0/24 or 198.51.100.4",
  ...props
}: CidrInputProps) {
  return (
    <TagInput
      mono
      placeholder={placeholder}
      validate={(entry) =>
        isValidCidr(entry) ? null : `Invalid IP or CIDR block: "${entry}"`
      }
      {...props}
    />
  );
}
