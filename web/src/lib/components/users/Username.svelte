<script lang="ts">
  import { goto } from "$app/navigation";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import { DropdownMenu, Popover } from "bits-ui";
  import { onDestroy, type Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";

  import { SERVER } from "#lib/chat/notices.js";
  import * as Menu from "#lib/components/ui/menu/menu.js";
  import { copyText } from "#lib/feedback/clipboard.svelte.js";
  import { holdListOf } from "#lib/lists/interaction.svelte.js";
  import { userHref } from "#lib/nav.js";
  import { session } from "#lib/session.svelte.js";
  import { USERNAMES } from "#lib/ui/bindings.js";
  import { cn } from "#lib/ui/cn.js";
  import { presenceDot } from "#lib/ui/dots.js";
  import { isPressed } from "#lib/ui/keys.js";
  import { safeArea } from "#lib/ui/safearea.svelte.js";
  import { canManage, links } from "#lib/users/actions.js";
  import { nameColor } from "#lib/users/colors.js";
  import { queueOf } from "#lib/users/groups.js";
  import {
    CLOSE_DELAY_MS,
    LOAD_DELAY_MS,
    LONG_PRESS_MS,
    OPEN_DELAY_MS,
    open
  } from "#lib/users/hover.svelte.js";
  import { users } from "#lib/users/users.svelte.js";

  import GroupBadge from "./GroupBadge.svelte";
  import NameText from "./NameText.svelte";
  import UserCard from "./UserCard.svelte";
  import UserManageItems from "./UserManageItems.svelte";
  import UserMenuItems from "./UserMenuItems.svelte";

  type Props = {
    /** the username, shown exactly as it is */
    name: string;
    /** the folder the name was shown with, which "Search shares" starts from */
    folder?: string;
    /**
     * a click opens the card and keeps it open, and a double click opens a private chat, as
     * names in a chat do; elsewhere a click goes to the profile
     */
    card?: boolean;
    /**
     * the name in its look with no link, card or menu, where a link can't go: an option a click
     * picks, a tooltip
     */
    plain?: boolean;
    /** a plain name breaks onto more lines rather than being cut, as the head of a card does */
    wrap?: boolean;
    /** a plain name's text drawn another way, as with what a search matched marked */
    children?: Snippet;
    class?: string;
  };

  let {
    name,
    folder,
    card = false,
    plain = false,
    wrap = false,
    children,
    class: className
  }: Props = $props();

  const me = Symbol("username");
  let link = $state<HTMLAnchorElement | null>(null);
  let cardBox = $state<HTMLElement | null>(null);
  let shown = $state<"card" | "menu" | null>(null);
  /** the card was opened from the keyboard, so focus goes into it and back to the link after */
  let keyboard = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let pressed = false;
  /** the card was opened by a click, which keeps it open when the pointer leaves */
  let clicked = false;
  /**
   * where the pointer is among the parts of the hover card: the name, the card and the card's
   * menu, which renders outside the card. The card closes when it is in none of them
   */
  const over = { name: false, card: false, menu: false };

  const user = $derived(users.get(name));
  const queue = $derived(user ? queueOf(user) : null);
  const to = $derived(links(name, folder));
  const readWrite = $derived(session.can("readWrite"));

  // another username's card or menu opening closes this one
  const active = $derived(open.owner === me ? shown : null);
  // the list the name is in holds still while its card or menu is open
  $effect(() => (active ? holdListOf(link) : undefined));
  // the user scrolling the page under the card closes it. A list that moves itself, to keep
  // its view as lines arrive, does not: the card follows its name, and hides while the name is
  // out of view
  $effect(() => {
    if (active !== "card") return;
    const close = (e: Event) => {
      // the card's menu and the one that opens from it render outside the card
      const inside =
        e.target instanceof Element &&
        (cardBox?.contains(e.target) || e.target.closest('[role="menu"]'));
      if (!inside) hide();
    };
    const options = { capture: true, passive: true };
    window.addEventListener("wheel", close, options);
    window.addEventListener("touchmove", close, options);
    return () => {
      window.removeEventListener("wheel", close, options);
      window.removeEventListener("touchmove", close, options);
    };
  });

  // a name that goes away takes its wait with it: one removed under the pointer never sees the
  // pointer leave, and its card opening late would close the one that is open
  onDestroy(() => {
    if (timer !== undefined) clearTimeout(timer);
  });

  const show = (what: "card" | "menu", byKeyboard = false, byClick = false) => {
    clearTimeout(timer);
    clicked = byClick;
    keyboard = byKeyboard;
    over.card = over.menu = false;
    open.owner = me;
    shown = what;
    void users.load(name);
  };

  const hide = () => {
    clearTimeout(timer);
    if (keyboard && shown === "card") link?.focus();
    shown = null;
    keyboard = false;
    clicked = false;
    over.card = over.menu = false;
  };

  const later = (run: () => void, ms: number) => {
    clearTimeout(timer);
    timer = setTimeout(run, ms);
  };

  const enter = (e: PointerEvent) => {
    // touch has no hover card: a tap is a click, which opens the card on a name with `card` and
    // follows the link elsewhere, and a long press opens the menu
    if (e.pointerType === "touch") return;
    over.name = true;
    if (active === "card") settle();
    else if (!active) {
      // the card's figures are asked for ahead of it, so it opens filled. A pointer sweeping
      // over names rests on none long enough to ask
      later(() => {
        void users.load(name);
        later(() => show("card"), OPEN_DELAY_MS - LOAD_DELAY_MS);
      }, LOAD_DELAY_MS);
    }
  };

  const leave = (e: PointerEvent) => {
    if (e.pointerType === "touch") return;
    over.name = false;
    if (active === "card") settle();
    else if (!active) clearTimeout(timer);
  };

  /** keeps the open card while the pointer is on one of its parts, else closes it after a while */
  const settle = () => {
    // a note being typed in the card keeps it open wherever the pointer goes
    if (clicked || keyboard || cardBox?.querySelector("textarea:focus")) return;
    if (over.name || over.card || over.menu) clearTimeout(timer);
    else later(hide, CLOSE_DELAY_MS);
  };
  const point = (part: "card" | "menu", inside: boolean) => {
    over[part] = inside;
    settle();
  };

  const down = (e: PointerEvent) => {
    pressed = false;
    if (e.pointerType !== "touch") return;
    later(() => {
      pressed = true;
      show("menu");
    }, LONG_PRESS_MS);
  };

  const keydown = (e: KeyboardEvent) => {
    if (isPressed(USERNAMES.card, e)) {
      e.preventDefault();
      show("card", true);
    } else if (isPressed(USERNAMES.menu, e)) {
      e.preventDefault();
      show("menu", true);
    }
  };

  /**
   * the box a name sits in, no wider than its text or than the room it has. Its weight is the
   * name's, which a caller's class may change
   */
  const box = "inline-flex max-w-full min-w-0 items-center align-baseline font-medium";
  /** the name's own look, as a link or as text; the server's name has no color of a user's */
  const look: HTMLAttributes<HTMLElement> = $derived({
    dir: "auto",
    class: wrap ? "wrap-anywhere" : "truncate",
    style: name === SERVER ? undefined : `color: ${nameColor(name)}`
  });
</script>

<!-- a name as text, written with nothing between its tags, so text around it, as in a tooltip,
     reads on from the name without a space -->
{#snippet text(boxClass?: string)}
  <span class={cn(box, boxClass)}>
    <span {...look}>
      {#if children}{@render children()}{:else}<NameText {name} />{/if}
    </span>
  </span>
{/snippet}

{#snippet copyItem()}
  <Menu.Item onSelect={() => void copyText(name)}><CopyIcon />Copy username</Menu.Item>
{/snippet}

<!-- the card's More menu: what the name's menu has beside the card's own buttons and links -->
{#snippet cardItems()}
  <UserMenuItems {name} {folder} only={["search"]} />
  {#if canManage(name)}
    <UserManageItems {name} onsubpointer={(inside) => point("menu", inside)} />
    <Menu.Separator />
  {/if}
  {@render copyItem()}
{/snippet}

<!-- a plain name, or where the name the server's notices come from turns up, as in the events,
     which is no user -->
{#if plain || name === SERVER}
  {@render text(className)}
{:else}
  <!-- a name takes only its text's width: its menu opens from a right-click, a long press,
       or Shift+F10, never from a control beside it -->
  <span class={cn(box, className)}>
    <a
      bind:this={link}
      href={userHref(name)}
      {...look}
      aria-label={name.trim() === name ? undefined : name}
      class={[look.class, "underline-offset-2 hover:underline"]}
      onpointerenter={enter}
      onpointerleave={leave}
      onpointerdown={down}
      onpointerup={() => clearTimeout(timer)}
      onclick={(e) => {
        // the click that ends a long press only opened the menu
        if (pressed) e.preventDefault();
        pressed = false;
        // a modified click still opens the profile where the browser puts it
        if (!card || e.ctrlKey || e.metaKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        if (active === "card" && clicked) hide();
        else show("card", false, true);
      }}
      ondblclick={(e) => {
        if (!card || !readWrite) return;
        e.preventDefault();
        hide();
        void goto(to.message);
      }}
      oncontextmenu={(e) => {
        e.preventDefault();
        show("menu");
      }}
      onkeydown={keydown}>
      <NameText {name} />
    </a>

    <!-- the card and the menu render elsewhere through portals; kept inside the flex box, whose
       whitespace between children is not drawn, the name has no space after it -->
    {#if active === "card"}
      <Popover.Root open onOpenChange={(o) => !o && hide()}>
        <Popover.Portal>
          <Popover.Content
            bind:ref={cardBox}
            customAnchor={link}
            hideWhenDetached
            side="bottom"
            align="start"
            sideOffset={4}
            collisionPadding={safeArea.padding(8)}
            trapFocus={keyboard}
            onOpenAutoFocus={(e) => !keyboard && e.preventDefault()}
            onCloseAutoFocus={(e) => e.preventDefault()}
            onpointerenter={(e: PointerEvent) => e.pointerType !== "touch" && point("card", true)}
            onpointerleave={(e: PointerEvent) => e.pointerType !== "touch" && point("card", false)}
            onfocusout={settle}
            onclick={(e: MouseEvent) => {
              // following a link in the card closes it, opening one in another tab does not
              const followed = e.target instanceof Element && e.target.closest("a[href]");
              if (followed && !e.ctrlKey && !e.metaKey && !e.shiftKey) hide();
            }}
            role="dialog"
            aria-label={`Profile of ${name}`}
            class="z-50 w-80 max-w-[calc(100vw-1rem)] rounded-card border bg-overlay p-3 text-fg shadow-raised outline-none motion-safe:animate-popover-in">
            <UserCard
              {name}
              {user}
              menu={cardItems}
              onmenupointer={(inside) => point("menu", inside)}
              onmenuchange={(opened) => !opened && point("menu", false)} />
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    {/if}

    {#if active === "menu"}
      <DropdownMenu.Root open onOpenChange={(o) => !o && hide()}>
        <Menu.Content customAnchor={link} align="start" class="min-w-52">
          <div class="flex items-center gap-2 px-2 py-1.5 text-xs">
            <span class={["size-2 rounded-full", presenceDot(user?.presence)]}></span>
            {@render text()}
            {#if queue}
              <span class="ml-auto"><GroupBadge group={queue} queue /></span>
            {/if}
          </div>
          <Menu.Separator />
          <UserMenuItems {name} {folder} />
          {#if canManage(name)}
            <Menu.Separator />
            <UserManageItems {name} />
          {/if}
          <Menu.Separator />
          {@render copyItem()}
        </Menu.Content>
      </DropdownMenu.Root>
    {/if}
  </span>
{/if}
