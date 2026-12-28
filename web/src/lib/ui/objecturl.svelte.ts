/**
 * A URL a page can show the file `file` gives by, null for none. Call it while the component is
 * being set up; a URL lasts until the file changes or the component goes
 */
export const objectUrl = (file: () => File | null): { readonly url: string | null } => {
  let url = $state<string | null>(null);
  $effect(() => {
    const held = file();
    if (!held) return;
    const made = URL.createObjectURL(held);
    url = made;
    return () => {
      URL.revokeObjectURL(made);
      url = null;
    };
  });
  return {
    get url() {
      return url;
    }
  };
};
