<script lang="ts">
  import { tick, untrack, type Snippet } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { CalendarDays, ChevronDown, ChevronLeft, ChevronRight } from '@lucide/svelte';
  import {
    EARLIEST_DATE,
    MAX_RANGE_DAYS,
    addDays,
    addMonths,
    customPeriod,
    daysBetween,
    formatDateRange,
    isDate,
    periodDates,
    periodLabel,
    periodOptions,
    shiftPeriod,
    type Period
  } from '#lib/app-routes.ts';

  let {
    period,
    today,
    onchange,
    narrowExtra
  }: {
    period: Period;
    /** Today's date (YYYY-MM-DD) on the calendar the range is read in. */
    today: string;
    onchange: (period: Period) => void;
    /** Controls the header has no room for on phones (e.g. the comparison), shown in the sheet there. */
    narrowExtra?: Snippet;
  } = $props();

  const id = $props.id();
  let panel = $state<HTMLElement>();
  let calendar = $state<HTMLElement>();
  let startInput = $state<HTMLInputElement>();
  let endInput = $state<HTMLInputElement>();

  const monthOf = (date: string) => `${date.slice(0, 8)}01`;
  const initial = untrack(() => periodDates(period, today));
  // The range being picked; nothing changes until it is applied.
  let start = $state<string | null>(initial.from);
  let end = $state<string | null>(initial.to);
  let hover = $state<string | null>(null);
  /** Fields holding text that is not a date. */
  let unreadable = $state({ start: false, end: false });
  /** The first of the right-hand month; the month before it shows on the left. */
  const initialCursor = untrack(() => (initial.to > today ? today : initial.to));
  let month = $state(monthOf(initialCursor));
  /** The one day in the calendar that takes keyboard focus (a roving tabindex). */
  let cursor = $state(initialCursor);

  /**
   * Writes the stored dates into both fields. A field's bound value is not rewritten when the
   * state behind it is unchanged, so text typed into it (a swapped date, an unreadable year)
   * would otherwise stay on screen.
   */
  function syncFields() {
    if (startInput) startInput.value = start ?? '';
    if (endInput) endInput.value = end ?? '';
    unreadable = { start: false, end: false };
  }
  function reset() {
    const dates = periodDates(period, today);
    start = dates.from;
    end = dates.to;
    hover = null;
    syncFields();
    // A range in the future (only reachable by editing a link) opens on today's month.
    cursor = dates.to > today ? today : dates.to;
    month = monthOf(cursor);
  }
  // A new period replaces the draft; a new day (at midnight) only moves the calendar's limits,
  // so a range being picked survives it.
  let shown = untrack(() => period);
  $effect(() => {
    if (period === shown) return;
    shown = period;
    untrack(reset);
  });

  const current = $derived(periodDates(period, today));
  const label = $derived(periodLabel(period));
  const previous = $derived(shiftPeriod(period, -1, today));
  const next = $derived(shiftPeriod(period, 1, today));
  // Phones get one month at a time; wider screens show the month before it as well.
  const narrow = typeof matchMedia === 'function' ? new MediaQuery('max-width: 780px') : null;
  const months = $derived(narrow?.current ? [month] : [addMonths(month, -1), month]);

  // The picked range in order; while choosing an end, the hovered day previews it.
  const picking = $derived(start !== null && end === null);
  const ends = $derived.by(() => {
    if (!start) return null;
    const other = end ?? hover ?? start;
    return start <= other ? { from: start, to: other } : { from: other, to: start };
  });
  const chosen = $derived(start ? (end && end < start ? { from: end, to: start } : { from: start, to: end ?? start }) : null);
  /** A typed end with no start yet. */
  const startMissing = $derived(start === null && end !== null);
  const chosenDays = $derived(chosen ? daysBetween(chosen.from, chosen.to) + 1 : 0);
  const problem = $derived(
    unreadable.start || unreadable.end ? 'Enter a valid date'
    : !chosen || startMissing ? 'Pick a start date'
    : chosen.to > today ? 'Pick dates up to today'
    : chosen.from < EARLIEST_DATE ? `Pick dates from ${formatDateRange(EARLIEST_DATE, EARLIEST_DATE)} on`
    : chosenDays > MAX_RANGE_DAYS ? `Ranges can span up to ${MAX_RANGE_DAYS} days`
    : null
  );

  // The viewer's locale decides the first day of the week, where the browser reports it.
  const weekStart = (() => {
    try {
      const locale = new Intl.Locale(typeof navigator === 'undefined' ? 'en-US' : navigator.language) as Intl.Locale & {
        getWeekInfo?: () => { firstDay: number };
        weekInfo?: { firstDay: number };
      };
      return ((locale.getWeekInfo?.() ?? locale.weekInfo)?.firstDay ?? 7) % 7;
    } catch {
      return 0;
    }
  })();
  const utc = (date: string) => Date.parse(`${date}T00:00:00Z`);
  const weekday = (date: string) => new Date(utc(date)).getUTCDay();
  const monthName = new Intl.DateTimeFormat(undefined, { month: 'long', year: 'numeric', timeZone: 'UTC' });
  const dayName = new Intl.DateTimeFormat(undefined, { weekday: 'long', month: 'long', day: 'numeric', year: 'numeric', timeZone: 'UTC' });
  const weekdays = Array.from({ length: 7 }, (_, index) => {
    // 2023-01-01 was a Sunday.
    const date = `2023-01-0${1 + ((weekStart + index) % 7)}`;
    return {
      short: new Intl.DateTimeFormat(undefined, { weekday: 'narrow', timeZone: 'UTC' }).format(utc(date)),
      long: new Intl.DateTimeFormat(undefined, { weekday: 'long', timeZone: 'UTC' }).format(utc(date))
    };
  });
  /** A month as rows of seven days, padded with nulls before the 1st and after its last day. */
  function weeks(first: string) {
    const days: (string | null)[] = Array((weekday(first) - weekStart + 7) % 7).fill(null);
    for (let date = first; date.slice(0, 7) === first.slice(0, 7); date = addDays(date, 1)) days.push(date);
    while (days.length % 7) days.push(null);
    return Array.from({ length: days.length / 7 }, (_, row) => days.slice(row * 7, row * 7 + 7));
  }

  const disabled = (date: string) => date > today || date < EARLIEST_DATE || (picking && !!start && Math.abs(daysBetween(start, date)) >= MAX_RANGE_DAYS);
  /** The dates that can be picked now: the month buttons never leave them behind. */
  const reach = $derived.by(() => {
    if (!picking || !start) return { from: EARLIEST_DATE, to: today };
    const from = addDays(start, 1 - MAX_RANGE_DAYS);
    const to = addDays(start, MAX_RANGE_DAYS - 1);
    return { from: from > EARLIEST_DATE ? from : EARLIEST_DATE, to: to < today ? to : today };
  });
  /** The day holding the calendar's one tab stop: the cursor, or the first open day on screen. */
  const tabStop = $derived.by(() => {
    const shown = months.flatMap((first) => weeks(first).flat()).filter((date): date is string => date !== null);
    return shown.includes(cursor) && !disabled(cursor) ? cursor : (shown.find((date) => !disabled(date)) ?? null);
  });
  const within = (date: string, range: { from: string; to: string } | null) => !!range && date >= range.from && date <= range.to;

  function close() {
    try {
      panel?.hidePopover?.();
    } catch {
      // Already closed.
    }
  }
  function choose(value: Period) {
    close();
    if (value !== period) onchange(value);
  }
  function pick(date: string) {
    cursor = date;
    if (picking) end = date;
    else {
      start = date;
      end = null;
    }
    syncFields();
  }
  function apply() {
    if (!chosen || problem) return;
    choose(customPeriod(chosen.from, chosen.to));
  }
  function showMonth(date: string) {
    if (date < months[0]) month = months.length === 1 ? monthOf(date) : addMonths(date, 1);
    else if (date >= addMonths(month, 1)) month = monthOf(date);
  }
  function moveMonths(count: number) {
    month = addMonths(month, count);
    if (cursor < months[0] || cursor >= addMonths(month, 1)) cursor = month > today ? today : month;
  }
  function typed(which: 'start' | 'end', value: string) {
    // A value the field holds but that is not a date (e.g. a five-digit year) blocks Apply
    // until corrected, rather than leaving the previous date in the draft.
    unreadable = { ...unreadable, [which]: !!value && !isDate(value) };
    if (!value) {
      // A cleared field clears its end of the range, so Apply never uses a date no longer shown.
      if (which === 'start') start = null;
      else end = null;
      // The start left behind becomes the anchor for picking an end: bring it into view, or
      // drop it when it cannot be picked at all (so the next click starts a new range).
      if (start && (start > today || start < EARLIEST_DATE)) {
        start = null;
        syncFields();
      } else if (start) {
        cursor = start;
        showMonth(start);
      }
      return;
    }
    if (!isDate(value)) return;
    if (which === 'start') start = value;
    else end = value;
    // Keep the stored ends in order, so each field always edits the date it shows.
    if (start && end && end < start) [start, end] = [end, start];
    syncFields();
    // A date outside the calendar stays in its field with a message, but the calendar stays put.
    if (value < EARLIEST_DATE || value > today) return;
    cursor = value;
    showMonth(value);
  }

  async function onGridKey(event: KeyboardEvent) {
    if (event.altKey || event.ctrlKey || event.metaKey || !cursor) return;
    const back = (date: string) => (weekday(date) - weekStart + 7) % 7;
    const monthStep = event.shiftKey ? 12 : 1;
    const sameDay = (count: number) => {
      // The same day of a month count months away, or that month's last day.
      const first = addMonths(cursor, count);
      const last = addDays(addMonths(first, 1), -1);
      const target = `${first.slice(0, 8)}${cursor.slice(8)}`;
      return isDate(target) && target <= last ? target : last;
    };
    const moves: Record<string, () => string> = {
      ArrowLeft: () => addDays(cursor, -1),
      ArrowRight: () => addDays(cursor, 1),
      ArrowUp: () => addDays(cursor, -7),
      ArrowDown: () => addDays(cursor, 7),
      Home: () => addDays(cursor, -back(cursor)),
      End: () => addDays(cursor, 6 - back(cursor)),
      PageUp: () => sameDay(-monthStep),
      PageDown: () => sameDay(monthStep)
    };
    const move = moves[event.key];
    if (!move || !(event.target as HTMLElement).dataset?.date) return;
    // Arrow keys belong to the calendar while focus is on a day.
    event.preventDefault();
    const moved = move();
    const target = moved > today ? today : moved;
    // Days outside the allowed range keep focus where it is.
    if (disabled(target)) return;
    cursor = target;
    showMonth(cursor);
    await tick();
    calendar?.querySelector<HTMLButtonElement>(`[data-date="${cursor}"]`)?.focus();
  }

  async function ontoggle(event: Event) {
    if ((event as ToggleEvent).newState !== 'open') return;
    reset();
    await tick();
    (panel?.querySelector<HTMLElement>('.shortcuts [aria-pressed="true"]') ??
      calendar?.querySelector<HTMLElement>('[data-date][tabindex="0"]'))?.focus();
  }
</script>

<div class="range-control">
  <button
    type="button"
    class="step"
    aria-label="Previous period"
    title="Previous period"
    disabled={previous === null}
    onclick={() => previous !== null && onchange(previous)}><ChevronLeft size={16} /></button
  ><button
    type="button"
    class="trigger"
    popovertarget="{id}-panel"
    aria-label="Date range: {label}"
    title={formatDateRange(current.from, current.to)}
    ><CalendarDays size={16} aria-hidden="true" /><span>{label}</span><ChevronDown size={14} aria-hidden="true" /></button
  ><button
    type="button"
    class="step"
    aria-label="Next period"
    title="Next period"
    disabled={next === null}
    onclick={() => next !== null && onchange(next)}><ChevronRight size={16} /></button
  >
</div>

<div id="{id}-panel" class="range-popover" popover="auto" bind:this={panel} {ontoggle}>
  <div class="shortcuts" role="group" aria-label="Shortcuts">
    {#each periodOptions as option (option.value)}
      {@const dates = periodDates(option.value, today)}
      <button type="button" aria-pressed={option.value === period} onclick={() => choose(option.value)}
        ><span>{option.label}</span><small aria-hidden="true">{formatDateRange(dates.from, dates.to)}</small></button
      >
    {/each}
  </div>

  <div class="custom">
    <div class="typed">
      <label
        ><span>Start date</span><input
          bind:this={startInput}
          type="date"
          max={today}
          min={EARLIEST_DATE}
          value={start ?? ''}
          onchange={(event) => typed('start', event.currentTarget.value)}
        /></label
      >
      <span class="dash" aria-hidden="true">→</span>
      <label
        ><span>End date</span><input
          bind:this={endInput}
          type="date"
          max={today}
          min={EARLIEST_DATE}
          value={end ?? ''}
          onchange={(event) => typed('end', event.currentTarget.value)}
        /></label
      >
    </div>

    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="months" bind:this={calendar} onkeydown={onGridKey} onmouseleave={() => (hover = null)}>
      <div class="months-nav">
        <button
          type="button"
          class="nav"
          aria-label="Previous month"
          disabled={months[0] <= monthOf(reach.from)}
          onclick={() => moveMonths(-1)}><ChevronLeft size={16} /></button>
        <button
          type="button"
          class="nav"
          aria-label="Next month"
          disabled={month >= monthOf(reach.to)}
          onclick={() => moveMonths(1)}><ChevronRight size={16} /></button
        >
      </div>
      {#each months as first (first)}
        <table role="grid" aria-label={monthName.format(utc(first))}>
          <caption>{monthName.format(utc(first))}</caption>
          <thead>
            <tr>
              {#each weekdays as name}<th scope="col" abbr={name.long}>{name.short}</th>{/each}
            </tr>
          </thead>
          <tbody>
            {#each weeks(first) as week}
              <tr>
                {#each week as date}
                  {#if date}
                    <td
                      role="gridcell"
                      aria-selected={within(date, chosen)}
                      class:in-range={within(date, ends)}
                      class:range-start={date === ends?.from}
                      class:range-end={date === ends?.to}
                      ><button
                        type="button"
                        data-date={date}
                        tabindex={date === tabStop ? 0 : -1}
                        disabled={disabled(date)}
                        class:today={date === today}
                        aria-label="{dayName.format(utc(date))}{date === today ? ', today' : ''}"
                        onclick={() => pick(date)}
                        onmouseenter={() => (hover = date)}
                        onfocus={() => (cursor = date)}>{Number(date.slice(8))}</button
                      ></td
                    >
                  {:else}
                    <td></td>
                  {/if}
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      {/each}
    </div>

    {#if narrowExtra}<div class="narrow-extra">{@render narrowExtra()}</div>{/if}

    <footer>
      <p aria-live="polite">
        {#if problem && (chosen || !start)}
          <span class="hint">{problem}</span>
        {:else if chosen}
          <span>{formatDateRange(chosen.from, chosen.to)}</span>
          <strong>{chosenDays} {chosenDays === 1 ? 'day' : 'days'}</strong>
          {#if picking}<span class="hint">Pick an end date, or apply this day</span>{/if}
        {/if}
      </p>
      <div>
        <button type="button" class="secondary" onclick={close}>Cancel</button>
        <button type="button" class="primary" disabled={!!problem} onclick={apply}>Apply</button>
      </div>
    </footer>
  </div>
</div>

<style>
  .range-control {
    display: flex;
    align-items: center;
    height: 38px;
    border: 1px solid var(--line);
    background: var(--surface);
    border-radius: 8px;
    overflow: hidden;
  }
  .range-control button {
    border: 0;
    background: none;
    color: var(--text);
    height: 100%;
    display: inline-flex;
    align-items: center;
    cursor: pointer;
  }
  .range-control button:hover:not(:disabled) {
    background: var(--surface-2);
  }
  .range-control button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .step {
    width: 30px;
    justify-content: center;
    color: var(--muted) !important;
  }
  .step:disabled {
    opacity: 0.35;
    cursor: default !important;
  }
  .trigger {
    gap: 8px;
    padding: 0 10px;
    border-inline: 1px solid var(--line) !important;
    white-space: nowrap;
    font-weight: 600;
  }
  .trigger :global(svg:last-child) {
    color: var(--muted);
  }

  .range-popover {
    padding: 0;
    border: 1px solid var(--line);
    border-radius: 14px;
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 24px 64px rgba(4, 8, 13, 0.24);
    max-width: calc(100vw - 24px);
    max-height: calc(100dvh - 24px);
    overflow: auto;
  }
  .range-popover:popover-open {
    display: grid;
    grid-template-columns: 190px auto;
  }
  /* Anchored under the button where supported; elsewhere the popover keeps its centred default. */
  @supports (position-area: block-end) {
    .range-popover {
      inset: auto;
      margin: 8px 0 0;
      position-area: block-end span-inline-start;
      position-try-fallbacks: flip-inline;
    }
  }

  .shortcuts {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 12px 10px;
    border-inline-end: 1px solid var(--line);
    background: var(--surface-2);
  }
  .shortcuts button {
    border: 0;
    background: none;
    border-radius: 7px;
    padding: 6px 10px;
    text-align: start;
    cursor: pointer;
    display: grid;
    gap: 2px;
  }
  .shortcuts button span {
    font-weight: 600;
  }
  .shortcuts small {
    color: var(--muted);
    font-size: 10px;
  }
  .shortcuts button:hover {
    background: color-mix(in srgb, var(--accent) 9%, transparent);
  }
  .shortcuts button[aria-pressed='true'] {
    background: color-mix(in srgb, var(--accent) 15%, transparent);
    color: var(--accent-2);
  }
  .shortcuts button[aria-pressed='true'] small {
    color: inherit;
  }

  .custom {
    padding: 16px 18px 14px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .typed {
    display: flex;
    align-items: end;
    gap: 10px;
  }
  .typed label {
    flex: 1;
    display: grid;
    gap: 5px;
    font-size: 10px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--muted);
  }
  .typed input {
    min-height: 36px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--text);
    border-radius: 8px;
    padding: 0 9px;
    font-size: 13px;
    letter-spacing: normal;
    text-transform: none;
    color-scheme: light dark;
  }
  .typed input:focus {
    outline: none;
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 15%, transparent);
  }
  .dash {
    color: var(--muted);
    padding-bottom: 9px;
  }

  .months-nav {
    position: absolute;
    inset-inline: -6px;
    top: 0;
    display: flex;
    justify-content: space-between;
    pointer-events: none;
  }
  .nav {
    pointer-events: auto;
    width: 30px;
    height: 30px;
    display: grid;
    place-items: center;
    border: 1px solid var(--line);
    border-radius: 7px;
    background: var(--surface);
    cursor: pointer;
  }
  .nav:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--accent);
  }
  .nav:disabled {
    opacity: 0.35;
    cursor: default;
  }

  .months {
    position: relative;
    display: flex;
    gap: 22px;
  }
  table {
    border-collapse: separate;
    border-spacing: 0 3px;
    width: auto;
  }
  caption {
    font: 700 14px Manrope, ui-sans-serif, system-ui, -apple-system, 'Segoe UI', sans-serif;
    height: 30px;
    line-height: 30px;
    margin-bottom: 6px;
  }
  th {
    border: 0;
    padding: 0 0 4px;
    text-align: center;
    font-size: 10px;
    color: var(--muted);
    font-weight: 600;
  }
  td {
    border: 0;
    padding: 0;
    width: 36px;
    height: 34px;
    text-align: center;
  }
  td.in-range {
    background: color-mix(in srgb, var(--accent) 13%, transparent);
  }
  td.range-start {
    border-start-start-radius: 9px;
    border-end-start-radius: 9px;
  }
  td.range-end {
    border-start-end-radius: 9px;
    border-end-end-radius: 9px;
  }
  td button {
    width: 34px;
    height: 34px;
    border: 0;
    border-radius: 9px;
    background: none;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
    cursor: pointer;
    position: relative;
  }
  td button:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
  }
  td button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  td button:disabled {
    color: var(--muted);
    opacity: 0.4;
    cursor: default;
  }
  td button.today::after {
    content: '';
    position: absolute;
    left: 50%;
    bottom: 4px;
    width: 4px;
    height: 4px;
    margin-left: -2px;
    border-radius: 50%;
    background: var(--accent);
  }
  td.range-start button,
  td.range-end button {
    background: var(--accent);
    color: #fff;
    font-weight: 700;
  }
  td.range-start button.today::after,
  td.range-end button.today::after {
    background: #fff;
  }

  footer {
    margin-top: auto;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  footer p {
    margin: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 8px;
    font-size: 12px;
  }
  footer strong {
    color: var(--accent-2);
  }
  .hint {
    color: var(--muted);
  }
  footer div {
    display: flex;
    gap: 8px;
  }
  footer button {
    min-height: 34px;
  }

  @media (max-width: 780px) {
    .range-control :global(svg.lucide-calendar-days) {
      display: none;
    }
    .trigger {
      padding: 0 8px;
      font-size: 12px;
    }
    .step {
      width: 26px;
    }
    .range-popover {
      inset: auto 0 0 0;
      margin: 0;
      width: 100%;
      max-width: none;
      max-height: 88dvh;
      border-radius: 18px 18px 0 0;
      position-area: none;
    }
    .range-popover:popover-open {
      grid-template-columns: minmax(0, 1fr);
    }
    .range-popover::backdrop {
      background: rgba(4, 8, 13, 0.45);
    }
    .shortcuts {
      flex-direction: row;
      overflow-x: auto;
      scrollbar-width: none;
      border-inline-end: 0;
      border-bottom: 1px solid var(--line);
      padding: 10px 12px;
    }
    .shortcuts button {
      flex: none;
      border: 1px solid var(--line);
      border-radius: 999px;
      padding: 6px 12px;
      background: var(--surface);
    }
    .shortcuts small {
      display: none;
    }
    .custom {
      align-items: center;
    }
    .typed,
    footer {
      align-self: stretch;
    }
  }
  .narrow-extra {
    display: none;
  }
  @media (max-width: 440px) {
    .narrow-extra {
      display: block;
      align-self: stretch;
    }
    .narrow-extra :global(.date-picker) {
      width: 100%;
    }
    .narrow-extra :global(select) {
      flex: 1;
    }
    .trigger span {
      max-width: 112px;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }
</style>
