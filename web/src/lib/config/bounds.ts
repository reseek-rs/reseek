import type { Field } from "./sections";

/** Why `n` breaks the bounds of `field`, null when it keeps them */
export const boundsProblem = ({ min, max }: Pick<Field, "min" | "max">, n: number) => {
  if (min !== undefined && n < min) return `must be at least ${min}`;
  if (max !== undefined && n > max) return `must be at most ${max}`;
  return null;
};

/** Why `n` is no whole number within the bounds of `field`, null when it is one */
export const countProblem = (field: Pick<Field, "min" | "max">, n: number) =>
  Number.isInteger(n) ? boundsProblem(field, n) : "must be a whole number";

/** Whether a text option takes a count as well as words such as `real`. Only then has it bounds */
export const takesCount = ({ min, max }: Pick<Field, "min" | "max">) =>
  min !== undefined || max !== undefined;
