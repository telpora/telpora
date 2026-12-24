import type {
  ColumnFilterItem,
  ColumnSortItem,
  FilterOperator,
  FilterVariant,
} from "./types";
import {
  FILTER_OPERATORS,
  getFilterOperators,
  getIsActiveFilter,
  getIsValidFilterValue,
  getIsValuelessOperator,
  getPlainFilterOperator,
  normalizeColumnFilter,
} from "./utils";

const OPERATORS_BY_NAME = new Map<string, FilterOperator>(
  (Object.keys(FILTER_OPERATORS) as FilterOperator[]).flatMap(
    (operator): [string, FilterOperator][] => [
      [FILTER_OPERATORS[operator], operator],
      [operator.toLowerCase(), operator],
    ],
  ),
);

const MAX_OPERATOR_PART_COUNT = 3;

const LIST_OPERATORS = new Set<FilterOperator>([
  "inArray",
  "notInArray",
  "isBetween",
]);

export function parseSorting<TColumnId extends string = string>(
  value: string,
  allowedIds?: ReadonlySet<TColumnId> | readonly TColumnId[] | null,
): ColumnSortItem<TColumnId>[] | null {
  if (!value) return null;

  let parsed: ColumnSortItem[] | null = null;
  if (value.startsWith("[")) {
    try {
      const json: unknown = JSON.parse(value);
      if (
        Array.isArray(json) &&
        json.every(
          (item): item is ColumnSortItem =>
            typeof item === "object" &&
            item !== null &&
            typeof (item as ColumnSortItem).id === "string" &&
            typeof (item as ColumnSortItem).desc === "boolean",
        )
      ) {
        parsed = json;
      }
    } catch {
      return null;
    }
  } else {
    const sorting: ColumnSortItem[] = [];
    for (const part of value.split(",")) {
      const index = part.lastIndexOf(".");
      const order = part.slice(index + 1);
      if (index <= 0 || (order !== "asc" && order !== "desc")) return null;
      sorting.push({ id: part.slice(0, index), desc: order === "desc" });
    }
    parsed = sorting;
  }

  if (!parsed) return null;

  if (allowedIds) {
    const set =
      allowedIds instanceof Set
        ? (allowedIds as ReadonlySet<string>)
        : new Set<string>(allowedIds);
    if (!parsed.every((item) => set.has(item.id))) return null;
  }

  return parsed as ColumnSortItem<TColumnId>[];
}

export function serializeSorting(value: readonly ColumnSortItem[]): string {
  if (value.length === 0) return "";
  const compact = value
    .map((item) => `${item.id}.${item.desc ? "desc" : "asc"}`)
    .join(",");
  const parsed = parseSorting(compact);
  if (parsed && getIsSameSorting(parsed, value)) {
    return compact;
  }
  return JSON.stringify(value);
}

export function parseColumnFilter<TColumnId extends string>(
  id: TColumnId,
  variant: FilterVariant,
  param: string,
): ColumnFilterItem<TColumnId> | null {
  const { operator, rawValue } = splitFilterOperator(param, variant);
  const filter = normalizeColumnFilter(
    {
      id,
      variant,
      operator,
      value: getIsValuelessOperator(operator)
        ? ""
        : LIST_OPERATORS.has(operator)
          ? parseListValue(rawValue, operator)
          : rawValue,
    },
    variant,
  );

  if (!getIsActiveFilter(filter) || !getIsValidFilterValue(filter)) {
    return null;
  }

  return { ...filter, id };
}

export function serializeColumnFilter(filter: ColumnFilterItem): string {
  const name = FILTER_OPERATORS[filter.operator];
  if (getIsValuelessOperator(filter.operator)) return name;

  const rawValue = Array.isArray(filter.value)
    ? joinListValue(filter.value)
    : filter.value;

  if (
    filter.operator ===
    getPlainFilterOperator(filter.variant, Array.isArray(filter.value))
  ) {
    const implicit = parseColumnFilter(filter.id, filter.variant, rawValue);
    if (implicit && getIsSameFilter(implicit, filter)) {
      return rawValue;
    }
  }

  return `${name}.${rawValue}`;
}

export function getColumnFilters<TColumnId extends string>(
  columnIds: readonly TColumnId[],
  values: Partial<Record<string, ColumnFilterItem<TColumnId>[]>>,
): ColumnFilterItem<TColumnId>[] {
  return columnIds.flatMap((id) => {
    const filters = values[id];
    if (!Array.isArray(filters)) return [];

    return filters.map((filter, index) => ({
      ...filter,
      filterId: `${id}-${index}`,
    }));
  });
}

export function sortColumnFiltersByIds<TFilter extends ColumnFilterItem>(
  filters: TFilter[],
  columnIds: readonly string[],
): TFilter[] {
  const positions = new Map(columnIds.map((id, index) => [id, index]));
  return [...filters].sort(
    (a, b) =>
      (positions.get(a.id) ?? Number.POSITIVE_INFINITY) -
      (positions.get(b.id) ?? Number.POSITIVE_INFINITY),
  );
}

export function getColumnFiltersKey(filters: readonly ColumnFilterItem[]): string {
  return filters
    .map((filter) => `${filter.id}=${serializeColumnFilter(filter)}`)
    .sort()
    .join("&");
}

function splitFilterOperator(param: string, variant: FilterVariant) {
  const parts = param.split(".");

  for (
    let count = Math.min(MAX_OPERATOR_PART_COUNT, parts.length);
    count > 0;
    count--
  ) {
    const operator = OPERATORS_BY_NAME.get(
      parts.slice(0, count).join(".").toLowerCase(),
    );
    if (!operator || !getIsVariantOperator(variant, operator)) continue;
    if (count === parts.length && !getIsValuelessOperator(operator)) continue;

    return { operator, rawValue: parts.slice(count).join(".") };
  }

  return {
    operator: getPlainFilterOperator(variant, param.includes(",")),
    rawValue: param,
  };
}

function getIsVariantOperator(
  variant: FilterVariant,
  operator: FilterOperator,
): boolean {
  return getFilterOperators(variant).some((option) => option.value === operator);
}

export function parseListValue(
  rawValue: string,
  operator: FilterOperator,
): string[] {
  const items: string[] = [];
  let item = "";
  let isQuoted = false;
  let wasQuoted = false;

  for (let index = 0; index < rawValue.length; index++) {
    const char = rawValue[index];

    if (char === '"') {
      if (isQuoted && rawValue[index + 1] === '"') {
        item += char;
        index++;
      } else {
        isQuoted = !isQuoted;
        wasQuoted = true;
      }
    } else if (char === "," && !isQuoted) {
      items.push(wasQuoted ? item : item.trim());
      item = "";
      wasQuoted = false;
    } else {
      item += char;
    }
  }
  if (rawValue !== "") items.push(wasQuoted ? item : item.trim());

  if (operator === "isBetween") return [items[0] ?? "", items[1] ?? ""];
  return items.filter((val) => val !== "");
}

export function joinListValue(values: readonly string[]): string {
  return values
    .map((value) =>
      /[,"]/.test(value) || value !== value.trim()
        ? `"${value.replace(/"/g, '""')}"`
        : value,
    )
    .join(",");
}

export function getIsSameSorting(
  a: readonly ColumnSortItem[],
  b: readonly ColumnSortItem[],
): boolean {
  return (
    a.length === b.length &&
    a.every(
      (item, index) => item.id === b[index]?.id && item.desc === b[index]?.desc,
    )
  );
}

function getIsSameFilter(a: ColumnFilterItem, b: ColumnFilterItem): boolean {
  if (a.operator !== b.operator) return false;
  if (!Array.isArray(a.value) || !Array.isArray(b.value)) {
    return a.value === b.value;
  }
  const otherValue = b.value;
  return (
    a.value.length === otherValue.length &&
    a.value.every((item, index) => item === otherValue[index])
  );
}
