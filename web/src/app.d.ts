// See https://svelte.dev/docs/kit/types#app.d.ts
declare global {
  namespace App {
    interface PageState {
      /** the spectrogram screen was opened from a list in this tab, which Back returns to */
      fromList?: boolean;
    }
  }
}

export {};
