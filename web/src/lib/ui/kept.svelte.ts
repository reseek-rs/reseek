/**
 * The last value `get` gave that was not null. A dialog about one thing is open while the thing
 * is set, and still draws it while it closes
 */
export const kept = <T>(get: () => T | null) => {
  let last: T | null = null;
  const value = $derived.by(() => (last = get() ?? last));
  return {
    get current() {
      return value;
    }
  };
};
