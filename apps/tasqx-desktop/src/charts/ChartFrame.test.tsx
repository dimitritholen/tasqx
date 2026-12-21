import { act, fireEvent, render, screen } from '@testing-library/react';
import { expect, test } from 'vitest';

import { screenKeys } from '../shell/ShellParts';
import { ActivitySquares } from './ActivitySquares';
import { ChartFrame } from './ChartFrame';
import { useChartKeys } from './chartKeys';

const Plain = ({ label }: { label: string }) => (
  <ChartFrame
    label={label}
    height={() => 100}
    count={10}
    indexAt={(x) => x}
    anchor={() => ({ x: 0, y: 0 })}
    readout={(at) => ({ title: `day ${at}`, values: [] })}
  >
    {(_, index) => <text>{index === null ? 'none' : `on ${index}`}</text>}
  </ChartFrame>
);

const Strip = () => <output>{screenKeys('charts', useChartKeys()).map((key) => `${key.keys} ${key.label}`).join(', ')}</output>;
const strip = () => screen.getByRole('status').textContent;
const plot = (name: string | RegExp) => screen.getByRole('slider', { name });

test('the strip names the arrows of the chart that has the focus: days on a line, weeks on the calendar', () => {
  render(
    <>
      <Strip />
      <Plain label="Line" />
      <ActivitySquares days={Array.from({ length: 14 }, (_, at) => Date.UTC(2026, 0, 5 + at))} counts={Array(14).fill(0)} now={Date.UTC(2026, 0, 18)} />
    </>,
  );
  expect(strip()).toBe('1–4 chart, ? keys');
  act(() => plot('Line').focus());
  expect(strip()).toBe('←/→ day, 1–4 chart, ? keys');
  act(() => plot(/^Done per day/).focus());
  expect(strip()).toBe('←/→ week, ↑/↓ day, 1–4 chart, ? keys');
  act(() => plot(/^Done per day/).blur());
  expect(strip()).toBe('1–4 chart, ? keys');
});

test('a chart that leaves takes only its own keys off the strip', () => {
  const both = (second: boolean) => (
    <>
      <Strip />
      <Plain label="Line" />
      {second && <Plain label="Other" />}
    </>
  );
  const { rerender } = render(both(true));
  act(() => plot('Line').focus());
  rerender(both(false));
  expect(strip()).toBe('←/→ day, 1–4 chart, ? keys');
});

test('the pointer shows its own point and leaves the one the keys chose alone', () => {
  render(<Plain label="Line" />);
  const line = plot('Line');
  act(() => line.focus());
  fireEvent.keyDown(line, { key: 'Home' });
  fireEvent.keyDown(line, { key: 'ArrowRight' });
  expect(line).toHaveAttribute('aria-valuetext', 'day 1');
  fireEvent.pointerMove(line, { clientX: 7, clientY: 5 });
  expect(line.querySelector('text')).toHaveTextContent('on 7');
  expect(line).toHaveAttribute('aria-valuetext', 'day 1');
  fireEvent.pointerLeave(line);
  expect(line.querySelector('text')).toHaveTextContent('on 1');
  fireEvent.keyDown(line, { key: 'ArrowRight' });
  expect(line).toHaveAttribute('aria-valuetext', 'day 2');
});
