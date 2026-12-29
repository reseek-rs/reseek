import { valueAt } from "#lib/config/values.js";

const NAMES = new Intl.DisplayNames(undefined, { type: "region" });

/**
 * the named regions that are outside ISO 3166-1, whose codes the country database gives. XK is
 * outside it too but stays allowed, as the code in common use for Kosovo
 */
const NO_COUNTRY = new Set("AC CP CQ DG EA EU EZ IC QO TA UN XA XB ZZ".split(" "));

/** The name of the country with the two-letter `code`; the code itself when it has none */
export const countryName = (code: string): string => NAMES.of(code) ?? code;

/**
 * The countries typed in `text` as two-letter codes apart by commas or spaces, each once, or what
 * is wrong with the first that is none. An old or common code becomes the one the country
 * database uses, as UK becomes GB
 */
export const countriesIn = (text: string): string[] | { error: string } => {
  const codes: string[] = [];
  for (const typed of text.split(/[\s,]+/).filter(Boolean)) {
    if (!/^[a-z]{2}$/i.test(typed)) return { error: `${typed} is not a two-letter country code` };
    const code = new Intl.Locale(`und-${typed}`).region ?? typed.toUpperCase();
    if (NO_COUNTRY.has(code) || countryName(code) === code)
      return { error: `No country has the code ${typed}` };
    if (!codes.includes(code)) codes.push(code);
  }
  return codes;
};

/** The codes of the countries whose users are in `group`, an entry of the groups of the options */
export const countriesOf = (group: unknown): string[] =>
  (valueAt(group, "countries") ?? []) as string[];
