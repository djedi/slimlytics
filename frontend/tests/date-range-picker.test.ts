import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import DateRangePicker from '../src/lib/components/DateRangePicker.svelte';
import type { Period } from '../src/lib/app-routes';

const today = '2026-12-01';
function setup(period: Period = 28) {
  const onchange = vi.fn();
  render(DateRangePicker, { period, today, onchange });
  return onchange;
}
const day = (label: RegExp) => screen.getByRole('button', { name: label });

describe('date range picker', () => {
  // jsdom hides closed popovers but has no Popover API to open one, so show the panel outright.
  const showPopovers = document.createElement('style');
  showPopovers.textContent = '[popover] { display: block; }';
  beforeAll(() => document.head.append(showPopovers));
  afterAll(() => showPopovers.remove());
  afterEach(cleanup);

  it('names the current range on its button', () => {
    setup(7);
    expect(screen.getByRole('button', { name: /Date range: Last 7 days/ })).toBeInTheDocument();
  });

  it('applies a shortcut straight away', async () => {
    const onchange = setup();
    await fireEvent.click(screen.getByRole('button', { name: 'Last 3 days' }));
    expect(onchange).toHaveBeenCalledWith(3);
  });

  it('marks the active shortcut', () => {
    setup('yesterday');
    expect(screen.getByRole('button', { name: 'Yesterday' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Today' })).toHaveAttribute('aria-pressed', 'false');
  });

  it('picks any range on the calendar and applies it', async () => {
    const onchange = setup();
    await fireEvent.click(day(/November 10, 2026/));
    await fireEvent.click(day(/November 4, 2026/));
    expect(screen.getByText('7 days')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    // Picked backwards, applied in order.
    expect(onchange).toHaveBeenCalledWith('2026-11-04..2026-11-10');
  });

  it('applies a single picked day', async () => {
    const onchange = setup();
    await fireEvent.click(day(/November 10, 2026/));
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onchange).toHaveBeenCalledWith('2026-11-10..2026-11-10');
  });

  it('does not offer days after today', () => {
    setup();
    expect(day(/December 2, 2026/)).toBeDisabled();
    expect(day(/December 1, 2026/)).toBeEnabled();
  });

  it('accepts typed dates', async () => {
    const onchange = setup();
    await fireEvent.change(screen.getByLabelText('Start date'), { target: { value: '2026-06-01' } });
    await fireEvent.change(screen.getByLabelText('End date'), { target: { value: '2026-06-30' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onchange).toHaveBeenCalledWith('2026-06-01..2026-06-30');
  });

  it('moves the calendar between months', async () => {
    setup();
    const grids = () => screen.getAllByRole('grid').map((grid) => grid.getAttribute('aria-label'));
    expect(grids()).toEqual(['November 2026', 'December 2026']);
    await fireEvent.click(screen.getByRole('button', { name: 'Previous month' }));
    expect(grids()).toEqual(['October 2026', 'November 2026']);
    expect(screen.getByRole('button', { name: 'Next month' })).toBeEnabled();
  });

  it('moves focus through days with the arrow keys', async () => {
    setup('yesterday');
    const start = day(/November 30, 2026/);
    expect(start).toHaveAttribute('tabindex', '0');
    start.focus();
    await fireEvent.keyDown(start, { key: 'ArrowLeft' });
    expect(day(/November 29, 2026/)).toHaveFocus();
    await fireEvent.keyDown(document.activeElement!, { key: 'ArrowUp' });
    expect(day(/November 22, 2026/)).toHaveFocus();
    // Never onto a day after today.
    await fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' });
    await fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' });
    expect(day(/December 1, 2026/)).toHaveFocus();
  });

  it('steps to the previous and next period', async () => {
    const onchange = setup(7);
    await fireEvent.click(screen.getByRole('button', { name: 'Previous period' }));
    expect(onchange).toHaveBeenCalledWith('2026-11-18..2026-11-24');
    expect(screen.getByRole('button', { name: 'Next period' })).toBeDisabled();
  });

  it('highlights the selected range on the calendar', () => {
    setup(3);
    const november = screen.getByRole('grid', { name: 'November 2026' });
    const selected = within(november).getAllByRole('gridcell').filter((cell) => cell.getAttribute('aria-selected') === 'true');
    expect(selected.map((cell) => cell.textContent?.trim())).toEqual(['29', '30']);
  });

  it('does not apply a date cleared from its field', async () => {
    const onchange = setup(7);
    await fireEvent.change(screen.getByLabelText('Start date'), { target: { value: '' } });
    expect(screen.getByRole('button', { name: 'Apply' })).toBeDisabled();
    await fireEvent.change(screen.getByLabelText('Start date'), { target: { value: '2026-11-20' } });
    await fireEvent.change(screen.getByLabelText('End date'), { target: { value: '' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    // With the end cleared, the start date alone is applied.
    expect(onchange).toHaveBeenCalledWith('2026-11-20..2026-11-20');
  });

  it('keeps keyboard focus off days the range cannot reach', async () => {
    setup('today');
    await fireEvent.click(day(/December 1, 2026/));
    const start = day(/December 1, 2026/);
    start.focus();
    // A year back is the 367-day limit; a week further is out of reach.
    await fireEvent.keyDown(start, { key: 'PageUp', shiftKey: true });
    expect(day(/December 1, 2025/)).toHaveFocus();
    await fireEvent.keyDown(document.activeElement!, { key: 'ArrowUp' });
    expect(day(/December 1, 2025/)).toHaveFocus();
    expect(day(/December 1, 2025/)).toHaveAttribute('tabindex', '0');
  });

  it('keeps each typed field editing the date it shows', async () => {
    const onchange = setup(7);
    // Typing an end before the start swaps them on screen and in the draft.
    await fireEvent.change(screen.getByLabelText('End date'), { target: { value: '2026-11-20' } });
    expect(screen.getByLabelText('Start date')).toHaveValue('2026-11-20');
    expect(screen.getByLabelText('End date')).toHaveValue('2026-11-25');
    await fireEvent.change(screen.getByLabelText('End date'), { target: { value: '' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onchange).toHaveBeenCalledWith('2026-11-20..2026-11-20');
  });

  it('keeps a range being picked when the day changes', async () => {
    const onchange = vi.fn();
    const { rerender } = render(DateRangePicker, { period: 28, today, onchange });
    await fireEvent.click(day(/November 10, 2026/));
    await fireEvent.click(day(/November 12, 2026/));
    await rerender({ period: 28, today: '2026-12-02', onchange });
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onchange).toHaveBeenCalledWith('2026-11-10..2026-11-12');
  });

  it('refuses typed dates before the earliest allowed', async () => {
    setup();
    await fireEvent.change(screen.getByLabelText('Start date'), { target: { value: '1969-12-01' } });
    expect(screen.getByRole('button', { name: 'Apply' })).toBeDisabled();
  });

  it('syncs both fields when a typed end flips a single day', async () => {
    const onchange = setup('today');
    await fireEvent.change(screen.getByLabelText('End date'), { target: { value: '2026-11-20' } });
    expect(screen.getByLabelText('Start date')).toHaveValue('2026-11-20');
    expect(screen.getByLabelText('End date')).toHaveValue('2026-12-01');
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onchange).toHaveBeenCalledWith('2026-11-20..2026-12-01');
  });

  it('opens on today for a range in the future', () => {
    setup('9999-12-01..9999-12-31');
    expect(screen.getAllByRole('grid').map((grid) => grid.getAttribute('aria-label'))).toEqual(['November 2026', 'December 2026']);
    expect(day(/December 1, 2026/)).toHaveAttribute('tabindex', '0');
  });

  it('does not move the calendar to a typed date it cannot show', async () => {
    setup();
    await fireEvent.change(screen.getByLabelText('Start date'), { target: { value: '0099-01-15' } });
    expect(screen.getAllByRole('grid').map((grid) => grid.getAttribute('aria-label'))).toEqual(['November 2026', 'December 2026']);
    expect(screen.getByRole('button', { name: 'Apply' })).toBeDisabled();
  });

  it('blocks Apply while a field holds something that is not a date', async () => {
    setup(7);
    await fireEvent.change(screen.getByLabelText('End date'), { target: { value: '10000-01-01' } });
    expect(screen.getByRole('button', { name: 'Apply' })).toBeDisabled();
    expect(screen.getByText('Enter a valid date')).toBeInTheDocument();
    await fireEvent.change(screen.getByLabelText('End date'), { target: { value: '2026-11-30' } });
    expect(screen.getByRole('button', { name: 'Apply' })).toBeEnabled();
  });

  it('clears an unreadable field once the fields are rewritten', async () => {
    setup(7);
    await fireEvent.change(screen.getByLabelText('End date'), { target: { value: '10000-01-01' } });
    await fireEvent.click(day(/November 10, 2026/));
    expect(screen.getByLabelText('End date')).toHaveValue('');
    await fireEvent.click(day(/November 12, 2026/));
    expect(screen.getByRole('button', { name: 'Apply' })).toBeEnabled();
  });

  it('keeps the month buttons within reach of a picked start', async () => {
    setup('today');
    await fireEvent.click(day(/December 1, 2026/));
    const previous = screen.getByRole('button', { name: 'Previous month' });
    for (let i = 0; i < 20 && !(previous as HTMLButtonElement).disabled; i++) await fireEvent.click(previous);
    // The earliest end within 367 days is November 30, 2025.
    expect(screen.getAllByRole('grid').map((grid) => grid.getAttribute('aria-label'))).toEqual(['November 2025', 'December 2025']);
    expect(day(/November 30, 2025/)).toBeEnabled();
    expect(day(/November 29, 2025/)).toBeDisabled();
    const stops = document.querySelectorAll<HTMLButtonElement>('[data-date][tabindex="0"]');
    expect(stops).toHaveLength(1);
    expect(stops[0]).toBeEnabled();
  });

  it('brings the start back into view when the end is cleared', async () => {
    setup('today');
    const previous = screen.getByRole('button', { name: 'Previous month' });
    for (let i = 0; i < 20; i++) await fireEvent.click(previous);
    await fireEvent.change(screen.getByLabelText('End date'), { target: { value: '' } });
    expect(screen.getAllByRole('grid').map((grid) => grid.getAttribute('aria-label'))).toEqual(['November 2026', 'December 2026']);
    expect(day(/December 1, 2026/)).toHaveAttribute('tabindex', '0');
  });

  it('lets the next click start over when a cleared end leaves an unpickable start', async () => {
    const onchange = setup('2030-01-01..2030-01-02');
    await fireEvent.change(screen.getByLabelText('End date'), { target: { value: '' } });
    expect(screen.getByLabelText('Start date')).toHaveValue('');
    await fireEvent.click(day(/November 10, 2026/));
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onchange).toHaveBeenCalledWith('2026-11-10..2026-11-10');
  });
});
