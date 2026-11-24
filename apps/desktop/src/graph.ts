// A small force-directed graph renderer. No dependency, no canvas: plain SVG so
// text stays crisp and nodes can be focused and clicked like any other element.
//
// Layout runs synchronously before the first paint. At the caps the backend
// enforces (150 nodes locally, 300 for the whole compendium) the O(n²)
// repulsion pass is a few milliseconds per tick, so it stays under ~100 ms.

export interface GraphNode {
  id: string;
  label: string;
  path: string | null;
  degree: number;
  missing: boolean;
}

export interface GraphEdge {
  source: string;
  target: string;
}

export interface GraphData {
  nodes: GraphNode[];
  edges: GraphEdge[];
  focus: string | null;
  truncated: boolean;
}

const SVG = "http://www.w3.org/2000/svg";

function svgEl<K extends keyof SVGElementTagNameMap>(
  tag: K,
  attrs: Record<string, string | number> = {},
): SVGElementTagNameMap[K] {
  const node = document.createElementNS(SVG, tag);
  for (const [key, value] of Object.entries(attrs)) {
    node.setAttribute(key, String(value));
  }
  return node;
}

interface SimNode {
  node: GraphNode;
  x: number;
  y: number;
  vx: number;
  vy: number;
}

/** Draws the graph into `host`; the returned function tears the listeners down. */
export function renderGraph(
  host: HTMLElement,
  data: GraphData,
  onOpen: (node: GraphNode) => void,
): () => void {
  host.replaceChildren();

  const width = Math.max(360, Math.round(host.clientWidth || 900));
  const height = Math.max(320, Math.round(host.clientHeight || 700));

  const svg = svgEl("svg", { viewBox: `0 0 ${width} ${height}` });
  svg.classList.add("graph-svg");
  const viewport = svgEl("g");
  svg.append(viewport);
  host.append(svg);

  if (data.nodes.length === 0) {
    const empty = document.createElement("div");
    empty.className = "graph-empty";
    empty.textContent =
      "Nothing to draw yet — links between notes appear here.";
    host.append(empty);
    return () => host.replaceChildren();
  }

  const radius = Math.min(width, height) * 0.3;
  const sim: SimNode[] = data.nodes.map((node, index) => {
    const angle = index * 2.399963229728653; // golden angle
    return {
      node,
      x: width / 2 + Math.cos(angle) * radius,
      y: height / 2 + Math.sin(angle) * radius,
      vx: 0,
      vy: 0,
    };
  });
  const byId = new Map(sim.map((s) => [s.node.id, s]));
  const edges = data.edges
    .map((edge) => ({ a: byId.get(edge.source), b: byId.get(edge.target) }))
    .filter(
      (edge): edge is { a: SimNode; b: SimNode } => Boolean(edge.a && edge.b),
    );

  const ticks = sim.length > 140 ? 170 : 240;
  for (let tick = 0; tick < ticks; tick++) {
    for (let i = 0; i < sim.length; i++) {
      const a = sim[i];
      for (let j = i + 1; j < sim.length; j++) {
        const b = sim[j];
        let dx = a.x - b.x;
        let dy = a.y - b.y;
        let d2 = dx * dx + dy * dy;
        if (d2 < 0.01) {
          // Coincident nodes: deterministic jitter, not randomness, so the
          // same graph lays out the same way twice.
          dx = ((i % 7) - 3) * 0.4 + 0.1;
          dy = ((j % 5) - 2) * 0.4 + 0.1;
          d2 = dx * dx + dy * dy;
        }
        const force = 1400 / d2;
        const distance = Math.sqrt(d2);
        a.vx += (dx / distance) * force;
        a.vy += (dy / distance) * force;
        b.vx -= (dx / distance) * force;
        b.vy -= (dy / distance) * force;
      }
    }
    for (const edge of edges) {
      const dx = edge.b.x - edge.a.x;
      const dy = edge.b.y - edge.a.y;
      const distance = Math.max(1, Math.hypot(dx, dy));
      const force = (distance - 72) * 0.02;
      edge.a.vx += (dx / distance) * force;
      edge.a.vy += (dy / distance) * force;
      edge.b.vx -= (dx / distance) * force;
      edge.b.vy -= (dy / distance) * force;
    }
    for (const point of sim) {
      point.vx += (width / 2 - point.x) * 0.002;
      point.vy += (height / 2 - point.y) * 0.002;
      point.vx *= 0.86;
      point.vy *= 0.86;
      point.x += point.vx;
      point.y += point.vy;
    }
  }

  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const point of sim) {
    minX = Math.min(minX, point.x);
    minY = Math.min(minY, point.y);
    maxX = Math.max(maxX, point.x);
    maxY = Math.max(maxY, point.y);
  }
  const centerX = (minX + maxX) / 2;
  const centerY = (minY + maxY) / 2;
  const spanX = Math.max(1, maxX - minX);
  const spanY = Math.max(1, maxY - minY);
  const baseScale = Math.min((width - 90) / spanX, (height - 90) / spanY, 2.2);

  let zoom = 1;
  let panX = 0;
  let panY = 0;
  const apply = () => {
    viewport.setAttribute(
      "transform",
      `translate(${width / 2 + panX} ${height / 2 + panY}) scale(${
        baseScale * zoom
      }) translate(${-centerX} ${-centerY})`,
    );
  };
  apply();

  for (const edge of edges) {
    const line = svgEl("line", {
      x1: edge.a.x,
      y1: edge.a.y,
      x2: edge.b.x,
      y2: edge.b.y,
    });
    line.classList.add("graph-edge");
    if (edge.a.node.missing || edge.b.node.missing) line.classList.add("missing");
    viewport.append(line);
  }

  const labelled = new Set(
    sim.length <= 60
      ? sim.map((point) => point.node.id)
      : [...sim]
          .sort((a, b) => b.node.degree - a.node.degree)
          .slice(0, 24)
          .map((point) => point.node.id),
  );

  for (const point of sim) {
    const group = svgEl("g");
    group.classList.add("graph-node");
    if (point.node.missing) group.classList.add("missing");
    if (data.focus === point.node.id) group.classList.add("focus");

    const nodeRadius = 3.2 + Math.min(9, Math.sqrt(point.node.degree) * 1.9);
    const circle = svgEl("circle", {
      cx: point.x,
      cy: point.y,
      r: nodeRadius,
      tabindex: 0,
    });
    const title = svgEl("title");
    title.textContent = point.node.missing
      ? `${point.node.label} (missing)`
      : point.node.label;
    circle.append(title);

    const activate = () => onOpen(point.node);
    group.addEventListener("click", (event) => {
      event.stopPropagation();
      activate();
    });
    group.addEventListener("keydown", (event) => {
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        activate();
      }
    });

    group.append(circle);
    if (labelled.has(point.node.id)) {
      const label = svgEl("text", {
        x: point.x,
        y: point.y - nodeRadius - 5,
        "text-anchor": "middle",
      });
      label.textContent =
        point.node.label.length > 28
          ? `${point.node.label.slice(0, 27)}…`
          : point.node.label;
      group.append(label);
    }
    viewport.append(group);
  }

  let dragging = false;
  let moved = 0;
  let lastX = 0;
  let lastY = 0;

  const onPointerDown = (event: PointerEvent) => {
    if ((event.target as Element).closest(".graph-node")) return;
    dragging = true;
    moved = 0;
    lastX = event.clientX;
    lastY = event.clientY;
    svg.setPointerCapture(event.pointerId);
    svg.style.cursor = "grabbing";
  };
  const onPointerMove = (event: PointerEvent) => {
    if (!dragging) return;
    panX += event.clientX - lastX;
    panY += event.clientY - lastY;
    lastX = event.clientX;
    lastY = event.clientY;
    moved += Math.abs(event.movementX) + Math.abs(event.movementY);
    apply();
  };
  const onPointerUp = (event: PointerEvent) => {
    dragging = false;
    svg.style.cursor = "";
    if (svg.hasPointerCapture(event.pointerId)) {
      svg.releasePointerCapture(event.pointerId);
    }
  };
  const onWheel = (event: WheelEvent) => {
    event.preventDefault();
    const factor = event.deltaY < 0 ? 1.12 : 0.89;
    zoom = Math.min(4, Math.max(0.3, zoom * factor));
    apply();
  };

  svg.addEventListener("pointerdown", onPointerDown);
  svg.addEventListener("pointermove", onPointerMove);
  svg.addEventListener("pointerup", onPointerUp);
  svg.addEventListener("pointercancel", onPointerUp);
  svg.addEventListener("wheel", onWheel, { passive: false });

  return () => {
    svg.removeEventListener("pointerdown", onPointerDown);
    svg.removeEventListener("pointermove", onPointerMove);
    svg.removeEventListener("pointerup", onPointerUp);
    svg.removeEventListener("pointercancel", onPointerUp);
    svg.removeEventListener("wheel", onWheel);
    host.replaceChildren();
  };
}
