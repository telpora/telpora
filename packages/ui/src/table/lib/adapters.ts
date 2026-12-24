import type {
  DataTableQueryAdapter,
  DataTableQueryWriteOptions,
} from "./types";

export function createMemoryAdapter(
  initial: Record<string, string | string[]> = {},
): DataTableQueryAdapter {
  const store = new Map<string, string[]>();
  const listeners = new Set<() => void>();

  for (const [key, val] of Object.entries(initial)) {
    const list = Array.isArray(val) ? val : [val];
    if (list.length > 0) store.set(key, list);
  }

  return {
    read(keys) {
      const result: Record<string, string[]> = {};
      for (const key of keys) {
        result[key] = store.get(key) ?? [];
      }
      return result;
    },
    readKeyOrder(keys) {
      const allowed = new Set(keys);
      return [...store.keys()].filter((k) => allowed.has(k));
    },
    write(patch) {
      for (const [key, val] of Object.entries(patch)) {
        if (val === null || (Array.isArray(val) && val.length === 0) || val === "") {
          store.delete(key);
        } else {
          store.set(key, Array.isArray(val) ? [...val] : [val]);
        }
      }
      for (const listener of listeners) listener();
    },
    subscribe(onChange) {
      listeners.add(onChange);
      return () => {
        listeners.delete(onChange);
      };
    },
  };
}

export function createUrlAdapter(): DataTableQueryAdapter {
  const listeners = new Set<() => void>();

  function getParams(): URLSearchParams {
    if (typeof window === "undefined") return new URLSearchParams();
    return new URLSearchParams(window.location.search);
  }

  return {
    read(keys) {
      const params = getParams();
      const result: Record<string, string[]> = {};
      for (const key of keys) {
        result[key] = params.getAll(key);
      }
      return result;
    },
    readKeyOrder(keys) {
      const allowed = new Set(keys);
      const seen = new Set<string>();
      for (const key of getParams().keys()) {
        if (allowed.has(key)) seen.add(key);
      }
      return [...seen];
    },
    write(patch, options?: DataTableQueryWriteOptions) {
      if (typeof window === "undefined") return;
      const params = getParams();

      for (const [key, val] of Object.entries(patch)) {
        params.delete(key);
        if (val === null || val === "") continue;
        if (Array.isArray(val)) {
          for (const item of val) {
            if (item !== "") params.append(key, item);
          }
        } else {
          params.append(key, val);
        }
      }

      const qs = params.toString();
      const nextUrl = `${window.location.pathname}${qs ? `?${qs}` : ""}${window.location.hash}`;
      if (options?.history === "push") {
        window.history.pushState(null, "", nextUrl);
      } else {
        window.history.replaceState(null, "", nextUrl);
      }
      for (const listener of listeners) listener();
    },
    subscribe(onChange) {
      listeners.add(onChange);
      if (typeof window !== "undefined") {
        window.addEventListener("popstate", onChange);
      }
      return () => {
        listeners.delete(onChange);
        if (typeof window !== "undefined") {
          window.removeEventListener("popstate", onChange);
        }
      };
    },
  };
}
