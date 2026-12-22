import type { Settings } from 'sigma/settings';
import type { NodeDisplayData, PartialButFor } from 'sigma/types';

import type { EdgeAttrs, NodeAttrs } from '../state/graph';
import type { Palette } from './graphRenderer';

/** Air between the box and what is in it. */
const PADDING = 3;
/** Where Sigma starts a label, from the edge of its node. */
const LABEL_GAP = 3;

export interface BoxStyle {
  palette: Palette;
  settings: Settings<NodeAttrs, EdgeAttrs>;
}

type DrawnNode = PartialButFor<NodeDisplayData, 'x' | 'y' | 'size' | 'label' | 'color'>;

/** The outline of the box: round about the node, straight about its label. */
function trace(context: CanvasRenderingContext2D, { x, y, size }: DrawnNode, box: { height: number; textWidth: number }): void {
  const half = box.height / 2;
  const radius = Math.max(size + PADDING, half);
  context.beginPath();
  if (box.textWidth === 0) {
    context.arc(x, y, radius, 0, Math.PI * 2);
  } else {
    const angle = Math.asin(half / radius);
    const right = x + size + LABEL_GAP + box.textWidth + 2 * PADDING;
    context.arc(x, y, radius, angle, -angle);
    context.lineTo(right, y - half);
    context.lineTo(right, y + half);
  }
  context.closePath();
}

/**
 * A selected or hovered node's label on a box in the colours of the theme.
 * Sigma's own box is white in every theme, under a label that is not.
 */
export function drawNodeBox(context: CanvasRenderingContext2D, node: DrawnNode, { palette, settings }: BoxStyle): void {
  const { labelSize, labelFont, labelWeight } = settings;
  const label = node.label ?? '';
  context.font = `${labelWeight} ${labelSize}px ${labelFont}`;
  trace(context, node, { height: labelSize + 2 * PADDING, textWidth: context.measureText(label).width });
  context.fillStyle = palette.raised;
  context.fill();
  context.lineWidth = 1;
  context.strokeStyle = palette.outline;
  context.stroke();
  context.fillStyle = palette.text;
  context.fillText(label, node.x + node.size + LABEL_GAP, node.y + labelSize / 3);
}
