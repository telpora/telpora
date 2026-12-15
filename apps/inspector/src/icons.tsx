interface IconProps {
  class?: string;
}

/**
 * Compact Telpora "Expose" mark matching `packages/ui/src/shell/telpora-mark.tsx`.
 */
export function TelporaMark({ class: className = "h-5 w-9 shrink-0" }: IconProps) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 12 64 36"
      aria-hidden="true"
      class={className}
    >
      <path
        fill-rule="evenodd"
        d="M14 38 A18 18 0 0 1 50 38 Z M32 24.5 A4.2 4.2 0 1 0 32 32.9 A4.2 4.2 0 1 0 32 24.5 Z"
        fill="var(--brand-accent)"
      />
      <rect x="4" y="35.5" width="56" height="8" rx="4" fill="currentColor" />
    </svg>
  );
}

/* Phosphor Regular SVG paths (256x256 canonical grid) — keeps standalone Preact bundle zero-React. */

export function SearchIcon({ class: className = "size-4" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M229.66,218.34l-50.07-50.06a88.11,88.11,0,1,0-11.31,11.31l50.06,50.07a8,8,0,0,0,11.32-11.32ZM40,112a72,72,0,1,1,72,72A72.08,72.08,0,0,1,40,112Z" />
    </svg>
  );
}

export function ReplayIcon({ class: className = "size-4" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M240,56v48a8,8,0,0,1-8,8H184a8,8,0,0,1,0-16H211.4L184.81,71.64A81.59,81.59,0,0,0,128,48a80,80,0,1,0,56.57,136.57,8,8,0,0,1,11.31,11.31A96,96,0,1,1,195.88,60.12L224,85.79V56a8,8,0,0,1,16,0Z" />
    </svg>
  );
}

export function TrashIcon({ class: className = "size-4" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M216,48H176V40a24,24,0,0,0-24-24H104A24,24,0,0,0,80,40v8H40a8,8,0,0,0,0,16h8V208a16,16,0,0,0,16,16H192a16,16,0,0,0,16-16V64h8a8,8,0,0,0,0-16ZM96,40a8,8,0,0,1,8-8h48a8,8,0,0,1,8,8v8H96Zm96,168H64V64H192ZM112,104v64a8,8,0,0,1-16,0V104a8,8,0,0,1,16,0Zm48,0v64a8,8,0,0,1-16,0V104a8,8,0,0,1,16,0Z" />
    </svg>
  );
}

export function CopyIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M216,32H88a8,8,0,0,0-8,8V80H40a8,8,0,0,0-8,8V216a8,8,0,0,0,8,8H168a8,8,0,0,0,8-8V176h40a8,8,0,0,0,8-8V40A8,8,0,0,0,216,32ZM160,208H48V96H160Zm48-48H176V88a8,8,0,0,0-8-8H96V48H208Z" />
    </svg>
  );
}

export function CheckIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M229.66,77.66l-128,128a8,8,0,0,1-11.32,0l-56-56a8,8,0,0,1,11.32-11.32L96,188.69,218.34,66.34a8,8,0,0,1,11.32,11.32Z" />
    </svg>
  );
}

export function SunIcon({ class: className = "size-4" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M120,40V16a8,8,0,0,1,16,0V40a8,8,0,0,1-16,0Zm72,88a64,64,0,1,1-64-64A64.07,64.07,0,0,1,192,128Zm-16,0a48,48,0,1,0-48,48A48.05,48.05,0,0,0,176,128ZM58.34,69.66A8,8,0,0,0,69.66,58.34l-16-16A8,8,0,0,0,42.34,53.66Zm0,116.68-16,16a8,8,0,0,0,11.32,11.32l16-16a8,8,0,0,0-11.32-11.32ZM192,72a8,8,0,0,0,5.66-2.34l16-16a8,8,0,0,0-11.32-11.32l-16,16A8,8,0,0,0,192,72Zm5.66,114.34a8,8,0,0,0-11.32,11.32l16,16a8,8,0,0,0,11.32-11.32ZM48,128a8,8,0,0,0-8-8H16a8,8,0,0,0,0,16H40A8,8,0,0,0,48,128Zm80,80a8,8,0,0,0-8,8v24a8,8,0,0,0,16,0V216A8,8,0,0,0,128,208Zm112-88H216a8,8,0,0,0,0,16h24a8,8,0,0,0,0-16Z" />
    </svg>
  );
}

export function MoonIcon({ class: className = "size-4" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M233.54,142.23a8,8,0,0,0-8-2,88.08,88.08,0,0,1-109.8-109.8,8,8,0,0,0-10-10,104.84,104.84,0,0,0-52.91,37A104,104,0,0,0,136,224a103.09,103.09,0,0,0,62.52-20.88,104.84,104.84,0,0,0,37-52.91A8,8,0,0,0,233.54,142.23ZM188.9,190.34A88,88,0,0,1,65.66,67.11a89,89,0,0,1,31.4-26A106,106,0,0,0,96,56,104.11,104.11,0,0,0,200,160a106,106,0,0,0,14.92-1.06A89,89,0,0,1,188.9,190.34Z" />
    </svg>
  );
}

export function PauseIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M200,32H152a16,16,0,0,0-16,16V208a16,16,0,0,0,16,16h48a16,16,0,0,0,16-16V48A16,16,0,0,0,200,32Zm0,176H152V48h48ZM104,32H56A16,16,0,0,0,40,48V208a16,16,0,0,0,16,16h48a16,16,0,0,0,16-16V48A16,16,0,0,0,104,32Zm0,176H56V48h48Z" />
    </svg>
  );
}

export function PlayIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M232.4,114.49,88.32,26.35a16,16,0,0,0-16.2-.3A15.86,15.86,0,0,0,64,39.87V216.13A15.94,15.94,0,0,0,80,232a16.07,16.07,0,0,0,8.36-2.35L232.4,141.51a15.81,15.81,0,0,0,0-27ZM80,215.94V40l143.83,88Z" />
    </svg>
  );
}

export function BoltIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M215.79,118.17a8,8,0,0,0-5-5.66L153.18,90.9l14.66-73.33a8,8,0,0,0-13.69-7l-112,120a8,8,0,0,0,3,13l57.63,21.61L88.16,238.43a8,8,0,0,0,13.69,7l112-120A8,8,0,0,0,215.79,118.17ZM109.37,214l10.47-52.38a8,8,0,0,0-5-9.06L62,132.71l84.62-90.66L136.16,94.43a8,8,0,0,0,5,9.06l52.8,19.8Z" />
    </svg>
  );
}

export function TerminalIcon({ class: className = "size-5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M122.05,134.25l-72,64a8,8,0,1,1-10.63-12L104,128,39.42,69.75a8,8,0,0,1,10.63-12l72,64a8,8,0,0,1,0,12.5ZM216,184H120a8,8,0,0,0,0,16h96a8,8,0,0,0,0-16Z" />
    </svg>
  );
}

export function EditIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M227.31,73.37,182.63,28.68a16,16,0,0,0-22.63,0L36.69,152A15.86,15.86,0,0,0,32,163.31V208a16,16,0,0,0,16,16H92.69A15.86,15.86,0,0,0,104,219.31L227.31,96a16,16,0,0,0,0-22.63ZM92.69,208H48V163.31l88-88L180.69,120ZM192,108.68,147.31,64l24-24L216,84.68Z" />
    </svg>
  );
}

export function DiffIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M208,32H48A16,16,0,0,0,32,48V208a16,16,0,0,0,16,16H208a16,16,0,0,0,16-16V48A16,16,0,0,0,208,32Zm0,176H136V48h72ZM48,48h72V208H48Zm56,80a8,8,0,0,1-8,8H88v8a8,8,0,0,1-16,0v-8H64a8,8,0,0,1,0-16h8v-8a8,8,0,0,1,16,0v8h8A8,8,0,0,1,104,128Zm96,0a8,8,0,0,1-8,8H152a8,8,0,0,1,0-16h40A8,8,0,0,1,200,128Z" />
    </svg>
  );
}

export function ShieldIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M208,40H48A16,16,0,0,0,32,56v58.78c0,89.61,75.82,119.34,91,124.39a15.53,15.53,0,0,0,10,0c15.2-5.05,91-34.78,91-124.39V56A16,16,0,0,0,208,40Zm0,74.79c0,78.42-66.35,104.62-80,109.18-13.53-4.51-80-30.69-80-109.18V56H208Z" />
    </svg>
  );
}

export function SparklesIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M208,144a15.78,15.78,0,0,1-10.42,14.94l-51.65,19-19,51.61a15.92,15.92,0,0,1-29.88,0L78,178l-51.62-19a15.92,15.92,0,0,1,0-29.88l51.65-19,19-51.61a15.92,15.92,0,0,1,29.88,0l19,51.65,51.61,19A15.78,15.78,0,0,1,208,144ZM152,48h16V64a8,8,0,0,0,16,0V48h16a8,8,0,0,0,0-16H184V16a8,8,0,0,0-16,0V32H152a8,8,0,0,0,0,16Zm88,32H224V64a8,8,0,0,0-16,0V80H192a8,8,0,0,0,0,16h16v16a8,8,0,0,0,16,0V96h16a8,8,0,0,0,0-16Z" />
    </svg>
  );
}

export function PlusIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M224,128a8,8,0,0,1-8,8H136v80a8,8,0,0,1-16,0V136H40a8,8,0,0,1,0-16h80V40a8,8,0,0,1,16,0v80h80A8,8,0,0,1,224,128Z" />
    </svg>
  );
}

export function XIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M205.66,194.34a8,8,0,0,1-11.32,11.32L128,139.31,61.66,205.66a8,8,0,0,1-11.32-11.32L116.69,128,50.34,61.66A8,8,0,0,1,61.66,50.34L128,116.69l66.34-66.35a8,8,0,0,1,11.32,11.32L139.31,128Z" />
    </svg>
  );
}

export function ChevronDownIcon({ class: className = "size-3.5" }: IconProps) {
  return (
    <svg viewBox="0 0 256 256" fill="currentColor" class={className} aria-hidden="true">
      <path d="M213.66,101.66l-80,80a8,8,0,0,1-11.32,0l-80-80A8,8,0,0,1,53.66,90.34L128,164.69l74.34-74.35a8,8,0,0,1,11.32,11.32Z" />
    </svg>
  );
}
