import type { Locator } from "@playwright/test";

/**
 * Scrolls what `list` scrolls in, itself or the nearest box around it that scrolls, half a screen
 * further every frame, as a fast fling brings new lines, for more frames than a scenario counts
 */
export const fling = (list: Locator) =>
  list.evaluate(
    (element) =>
      new Promise<void>((done) => {
        const scrolls = (box: Element) =>
          box.scrollHeight > box.clientHeight &&
          /auto|scroll/.test(getComputedStyle(box).overflowY);
        let box: Element | null = element;
        while (box && !scrolls(box)) box = box.parentElement;
        const scroller = box ?? document.documentElement;
        let frames = 0;
        const step = () => {
          scroller.scrollTop += scroller.clientHeight / 2;
          if (++frames > 130) done();
          else requestAnimationFrame(step);
        };
        step();
      })
  );
