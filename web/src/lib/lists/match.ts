/**
 * What a plain filter box keeps: a row whose fields hold every word of `text`, ignoring case,
 * each word in any one field. Empty text keeps every row
 */
export const matcher = (text: string) => {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  return (...fields: (string | null | undefined)[]) => {
    if (!words.length) return true;
    const held = fields.filter(Boolean).join("\n").toLowerCase();
    return words.every((word) => held.includes(word));
  };
};
