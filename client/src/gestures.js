import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { EDGE_PX, pullEvent, resetPull, VelocityTracker } from './drawer-motion.js';
import { TopBarMotion } from './top-bar-motion.js';

// Both vertical semicircles accept diagonals: the vertical projection only needs to
// reach 50% of the path. The remaining band belongs to the side drawer.
export function gestureAxis(dx, dy) {
  const distance = Math.hypot(dx, dy);
  if (distance < 8) return null;
  return Math.abs(dy) / distance >= 0.5 ? 'vertical' : 'horizontal';
}

const isControl = target => target?.closest('input, textarea, select, button, a, [contenteditable="true"], [role="switch"], [role="slider"]');
const NO_DRAG = 'input, textarea, select, [contenteditable="true"], [data-no-drag], [role="switch"], [role="slider"]';
const INTERACTIVE_TAP = 'button, a, [role="button"], [role="option"], [role="radio"], label';

// Pure decision helper exported for regression tests: prevents thumb-slop taps on buttons/switches
// or desktop mouse clicks on controls from being hijacked as a panel drag.
export function shouldStartPanelDrag({ dx, dy, axis = 'x', pointerType = 'touch', onInteractive = false }) {
  const dist = Math.hypot(dx, dy);
  if (onInteractive) {
    if (pointerType === 'mouse') return false;
    // Deliberate swipe required before stealing a touch that started on a button/label.
    if (dist < 24) return false;
    const main = axis === 'x' ? Math.abs(dx) : Math.abs(dy);
    const cross = axis === 'x' ? Math.abs(dy) : Math.abs(dx);
    if (axis === 'x' && dx < 0) return false; // right drawer only closes by swiping right
    return main >= cross * 1.6;
  }
  if (dist < 8) return false;
  const main = axis === 'x' ? Math.abs(dx) : Math.abs(dy);
  const cross = axis === 'x' ? Math.abs(dy) : Math.abs(dx);
  return main >= cross * 1.2;
}

// Native scrolling owns ordinary vertical gestures. Only the 30–45 degree band uses an explicit,
// exclusive touch gesture; cancelling its default from the start prevents two scroll owners and jumps.
export function useReadingGesture(ref, enabled) {
  useEffect(() => {
    const el = ref.current;
    if (!el || !enabled) return;
    let g = null, frame = 0, pendingY = null;
    const tracker = new VelocityTracker();
    const stop = () => { cancelAnimationFrame(frame); frame = 0; pendingY = null; };
    const flush = () => {
      frame = 0;
      if (!g || pendingY === null) return;
      el.scrollTop += g.lastY - pendingY;
      g.lastY = pendingY; pendingY = null;
    };
    const down = event => {
      stop(); g = null;
      if (event.touches?.length !== 1 || isControl(event.target)) return;
      const t = event.touches[0];
      g = { x: t.clientX, y: t.clientY, lastY: t.clientY, assist: false, time: performance.now() };
      tracker.reset(); tracker.push(t.clientY);
    };
    const move = event => {
      if (!g || event.touches?.length !== 1) return;
      const t = event.touches[0];
      if (!g.assist) {
        const dx = t.clientX - g.x, dy = t.clientY - g.y;
        const axis = gestureAxis(dx,dy);
        if (!axis) return;
        if (axis !== 'vertical' || Math.abs(dy) >= Math.abs(dx)) { g = null; return; }
        g.assist = true;
      }
      if (!event.cancelable) { g = null; stop(); return; }
      event.preventDefault();
      g.time = performance.now(); tracker.push(t.clientY,g.time); pendingY = t.clientY;
      if (!frame) frame = requestAnimationFrame(flush);
    };
    const end = () => {
      if (!g?.assist) { g = null; return; }
      cancelAnimationFrame(frame); flush();
      let velocity = performance.now() - g.time > 100 ? 0 : Math.max(-2500, Math.min(2500,-tracker.velocity()));
      g = null;
      let last = 0;
      const glide = now => {
        const dt = last ? Math.min(32,now-last) : 1000/60; last = now;
        const top = el.scrollTop; el.scrollTop += velocity * dt/1000;
        velocity *= Math.pow(.94,dt/16);
        frame = Math.abs(velocity)>25 && el.scrollTop!==top ? requestAnimationFrame(glide) : 0;
      };
      if (velocity) frame = requestAnimationFrame(glide);
    };
    const cancel = () => { g = null; stop(); };
    el.addEventListener('touchstart',down,{passive:true});
    el.addEventListener('touchmove',move,{passive:false});
    el.addEventListener('touchend',end,{passive:true});
    el.addEventListener('touchcancel',cancel,{passive:true});
    return () => { cancel(); el.removeEventListener('touchstart',down); el.removeEventListener('touchmove',move); el.removeEventListener('touchend',end); el.removeEventListener('touchcancel',cancel); };
  },[ref,enabled]);
}
// Opening the side menu: ONLY by dragging from the dot along the right edge (EDGE_PX strip, like the Samsung
// Edge panel handle), inwards and more horizontally than vertically. The panel follows the finger.
export function useDrawerGesture(onOpen, enabled = true, { edgePx = EDGE_PX, edgeOnly = true } = {}) {
  const ref = useRef(null), callback = useRef(onOpen), allowed = useRef(enabled);
  callback.current = onOpen;
  allowed.current = enabled; // the listeners stay attached: opening the drawer must not cut the drag in progress
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    let g = null;
    const threshold = edgePx || EDGE_PX;
    const down = e => {
      const nearRight = e.clientX >= window.innerWidth - threshold;
      const nearLeft = e.clientX <= threshold;
      const ok = allowed.current && e.pointerType === 'touch' && e.isPrimary && !isControl(e.target) && (edgeOnly ? nearRight : true);
      g = ok ? { id: e.pointerId, x: e.clientX, y: e.clientY, live: false, fromLeft: nearLeft } : null;
    };
    const move = e => {
      if (!g || e.pointerId !== g.id) return;
      if (!g.live) {
        const dx = e.clientX - g.x, dy = e.clientY - g.y;
        if (Math.hypot(dx, dy) < 8) return;
        const isLeftSwipe = dx < 0 && -dx > Math.abs(dy) * 1.2 && -dx >= 12;
        if (!isLeftSwipe) {
          if (Math.abs(dy) >= Math.abs(dx)) { g = null; return; }
          return;
        }
        g.live = true;
        try { el.setPointerCapture(g.id); } catch { /* no capture: carry on without it */ }
        resetPull();
        pullEvent('begin', g.x); // the panel grabs where the finger touched
        callback.current();
      }
      pullEvent('move', e.clientX);
    };
    const up = e => {
      if (!g || e.pointerId !== g.id) return;
      const live = g.live;
      g = null;
      if (live) pullEvent('end');
      try { el.releasePointerCapture(e.pointerId); } catch { /* already released */ }
    };
    el.addEventListener('pointerdown', down, { passive: true });
    el.addEventListener('pointermove', move, { passive: true });
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
    return () => {
      resetPull();
      el.removeEventListener('pointerdown', down); el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up); el.removeEventListener('pointercancel', up);
    };
  }, [edgePx, edgeOnly]);
  return { ref };
}

// Dragging an already open panel (drawer: x axis; sheet: y axis): the panel follows the finger both ways,
// you can "play" moving back and forth with the finger held down; on release, the spring decides open or closed.
export function usePanelDrag(ref, motionRef, { axis = 'x', enabled = true, attached = true } = {}) {
  const allowed = useRef(enabled);
  allowed.current = enabled;
  useEffect(() => {
    if (!attached) return;
    const el = ref.current;
    if (!el) return;
    let g = null;
    const pos = e => (axis === 'x' ? e.clientX : e.clientY);
    const down = e => {
      if (!allowed.current || !e.isPrimary || (e.pointerType === 'mouse' && e.button !== 0) || e.target.closest?.(NO_DRAG)) { g = null; return; }
      const onInteractive = !!e.target.closest?.(INTERACTIVE_TAP);
      g = { id: e.pointerId, x: e.clientX, y: e.clientY, live: false, pointerType: e.pointerType, onInteractive };
    };
    const move = e => {
      if (!g || e.pointerId !== g.id) return;
      if (!g.live) {
        const dx = e.clientX - g.x, dy = e.clientY - g.y;
        const motion = motionRef.current;
        if (!motion) { g = null; return; }
        const minDist = g.onInteractive ? 24 : 8;
        if (Math.hypot(dx, dy) < minDist) return;
        if (!shouldStartPanelDrag({ dx, dy, axis, pointerType: g.pointerType, onInteractive: g.onInteractive })) {
          g = null;
          return;
        }
        g.live = true;
        try { el.setPointerCapture(g.id); } catch { /* no capture: carry on without it */ }
        motion.begin(axis === 'x' ? g.x : g.y);
      }
      motionRef.current?.move(pos(e));
    };
    const up = e => {
      if (!g || e.pointerId !== g.id) return;
      const live = g.live;
      g = null;
      if (live) motionRef.current?.end();
      try { el.releasePointerCapture(e.pointerId); } catch { /* already released */ }
    };
    el.addEventListener('pointerdown', down, { passive: true });
    el.addEventListener('pointermove', move, { passive: true });
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
    return () => {
      el.removeEventListener('pointerdown', down); el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up); el.removeEventListener('pointercancel', up);
      if (g?.live) motionRef.current?.end();
    };
  }, [ref, motionRef, axis, attached]);
}


// Chat top bar as a 2-stage stealth soap bubble (top-bar-motion.js):
// 1. Default ('hidden'): pill is tucked out of sight while reading so no green dot stares at the user.
// 2. 1st pull-down from top edge (or while scrolled to top) -> 'peek': smoked-plum pill slides down.
// 3. 2nd pull-down (or tap on the revealed pill) -> pill dissolves into the swelling soap bubble, pops,
//    and releases the 4 floating islands ('open'). Closing returns straight to 'hidden'.
const TOP_BAR_REVEAL_PX = 24;
const TOP_BAR_SCROLL_REVEAL_PX = 42;
const TOP_BAR_CONCEAL_UP_PX = 18;
const TOP_BAR_SCROLL_DISMISS_PX = 24;

function topBarSafeTop() {
  if (typeof document === 'undefined' || typeof getComputedStyle !== 'function') return 0;
  return parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--sat')) || 0;
}

export function nextTopBarStage({ currentStage = 'hidden', action, dy = 0, scrollTop = 0, fromTopZone = false }) {
  if (action === 'scroll_dismiss') return currentStage === 'peek' ? 'hidden' : currentStage;
  if (action === 'body_tap') return currentStage === 'peek' ? 'hidden' : currentStage;
  if (action === 'swipe_up') return currentStage === 'peek' ? 'hidden' : currentStage;
  if (action === 'close_open') return 'hidden';
  if (action === 'pull_down') {
    if (currentStage === 'hidden') {
      const needed = fromTopZone ? TOP_BAR_REVEAL_PX : TOP_BAR_SCROLL_REVEAL_PX;
      if ((fromTopZone || scrollTop <= 2) && dy >= needed) return 'peek';
      return 'hidden';
    }
    if (currentStage === 'peek' && dy >= 6) return 'opening';
  }
  return currentStage;
}

export function useTopBar(enabled = true, { scrollRef } = {}) {
  const barRef = useRef(null), handleRef = useRef(null), bubbleRef = useRef(null), ringRef = useRef(null), revealZoneRef = useRef(null), motionRef = useRef(null);
  const [state, setState] = useState('closed');
  const [peek, setPeek] = useState(false);
  const peekRef = useRef(false);
  const motionStateRef = useRef('closed');
  const closingFromOpenRef = useRef(false);
  const peekScrollTopRef = useRef(0);

  const reveal = useCallback(() => {
    if (!enabled || motionStateRef.current !== 'closed') return;
    peekScrollTopRef.current = scrollRef?.current?.scrollTop ?? 0;
    peekRef.current = true;
    setPeek((prev) => (prev ? prev : true));
  }, [enabled, scrollRef]);

  const conceal = useCallback(() => {
    if (motionStateRef.current !== 'closed') return;
    peekRef.current = false;
    setPeek((prev) => (prev ? false : prev));
  }, []);

  useLayoutEffect(() => {
    const bar = barRef.current, handle = handleRef.current, bubble = bubbleRef.current, ring = ringRef.current;
    if (!enabled || !bar || !handle || !bubble || !ring) {
      motionRef.current?.destroy();
      motionRef.current = null;
      motionStateRef.current = 'closed';
      closingFromOpenRef.current = false;
      peekRef.current = false;
      setPeek((prev) => (prev ? false : prev));
      setState((prev) => (prev === 'closed' ? prev : 'closed'));
      return undefined;
    }
    const motion = new TopBarMotion({
      bar,
      handle,
      bubble,
      ring,
      origin: () => {
        const b = bubbleRef.current?.getBoundingClientRect?.();
        return b && b.width > 0 && b.height > 0 ? { x: b.left + b.width / 2, y: b.top + b.height / 2 } : null;
      },
      onState: (next) => {
        motionStateRef.current = next;
        if (next === 'open') {
          closingFromOpenRef.current = true;
        } else if (next === 'closing' && closingFromOpenRef.current) {
          peekRef.current = false;
          setPeek((prev) => (prev ? false : prev));
        } else if (next === 'closed') {
          if (closingFromOpenRef.current) {
            peekRef.current = false;
            setPeek((prev) => (prev ? false : prev));
          }
          closingFromOpenRef.current = false;
        }
        setState(next);
      },
    });
    motionRef.current = motion;
    return () => { motion.destroy(); motionRef.current = null; };
  }, [enabled]);

  const show = useCallback(() => {
    closingFromOpenRef.current = false;
    motionRef.current?.open();
  }, []);
  const hide = useCallback(() => {
    closingFromOpenRef.current = true;
    peekRef.current = false;
    setPeek((prev) => (prev ? false : prev));
    motionRef.current?.close();
  }, []);

  // Dragging the revealed pill: down drives the bubble burst; up tucks it back to hidden.
  useEffect(() => {
    if (!enabled) return undefined;
    const el = handleRef.current;
    if (!el) return undefined;
    let g = null;
    const down = e => {
      if (!e.isPrimary || (e.pointerType === 'mouse' && e.button !== 0)) return;
      g = { id: e.pointerId, y: e.clientY, live: false, dismissed: false };
      try { el.setPointerCapture(g.id); } catch { /* no capture: carry on without it */ }
    };
    const move = e => {
      if (!g || e.pointerId !== g.id || g.dismissed) return;
      const dy = e.clientY - g.y;
      if (!g.live) {
        if (dy <= -TOP_BAR_CONCEAL_UP_PX && motionStateRef.current === 'closed') {
          g.dismissed = true;
          el.dataset.dragged = '1';
          peekRef.current = false;
          setPeek((prev) => (prev ? false : prev));
          return;
        }
        if (dy < 6) return;
        g.live = true;
        closingFromOpenRef.current = false;
        motionRef.current?.begin(g.y);
      }
      motionRef.current?.move(e.clientY);
    };
    const up = e => {
      if (!g || e.pointerId !== g.id) return;
      const live = g.live;
      g = null;
      try { el.releasePointerCapture(e.pointerId); } catch { /* already released */ }
      if (live) { el.dataset.dragged = '1'; motionRef.current?.end(); }
    };
    el.addEventListener('pointerdown', down, { passive: true });
    el.addEventListener('pointermove', move, { passive: true });
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
    return () => {
      el.removeEventListener('pointerdown', down); el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up); el.removeEventListener('pointercancel', up);
    };
  }, [enabled]);

  // Invisible top-edge pull strip:
  // - Stage 1 ('hidden'): 1st pull-down reveals the pill ('peek') and consumes the gesture.
  // - Stage 2 ('peek'): 2nd pull-down drives the soap-bubble burst; swipe up tucks it back to 'hidden'.
  useEffect(() => {
    if (!enabled) return undefined;
    const zone = revealZoneRef.current;
    if (!zone) return undefined;
    let g = null;
    const down = e => {
      if (!e.isPrimary || (e.pointerType === 'mouse' && e.button !== 0)) return;
      if (motionStateRef.current !== 'closed') return;
      g = { id: e.pointerId, x: e.clientX, y: e.clientY, stageAtStart: peekRef.current ? 'peek' : 'hidden', consumed: false, live: false };
      try { zone.setPointerCapture(g.id); } catch { /* no capture: carry on without it */ }
    };
    const move = e => {
      if (!g || e.pointerId !== g.id || g.consumed) return;
      const dx = e.clientX - g.x;
      const dy = e.clientY - g.y;
      if (g.stageAtStart === 'hidden') {
        if (nextTopBarStage({ currentStage: 'hidden', action: 'pull_down', dy, fromTopZone: true }) === 'peek' && dy > Math.abs(dx) * 1.1) {
          g.consumed = true;
          peekScrollTopRef.current = scrollRef?.current?.scrollTop ?? 0;
          peekRef.current = true;
          setPeek((prev) => (prev ? prev : true));
        }
        return;
      }
      if (!g.live) {
        if (dy <= -TOP_BAR_CONCEAL_UP_PX && motionStateRef.current === 'closed') {
          g.consumed = true;
          peekRef.current = false;
          setPeek((prev) => (prev ? false : prev));
          return;
        }
        if (dy < 8 || dy <= Math.abs(dx) * 1.1) return;
        g.live = true;
        closingFromOpenRef.current = false;
        motionRef.current?.begin(g.y);
      }
      motionRef.current?.move(e.clientY);
    };
    const up = e => {
      if (!g || e.pointerId !== g.id) return;
      const live = g.live;
      g = null;
      try { zone.releasePointerCapture(e.pointerId); } catch { /* already released */ }
      if (live) motionRef.current?.end();
    };
    zone.addEventListener('pointerdown', down, { passive: true });
    zone.addEventListener('pointermove', move, { passive: true });
    zone.addEventListener('pointerup', up);
    zone.addEventListener('pointercancel', up);
    return () => {
      zone.removeEventListener('pointerdown', down); zone.removeEventListener('pointermove', move);
      zone.removeEventListener('pointerup', up); zone.removeEventListener('pointercancel', up);
    };
  }, [enabled, scrollRef]);

  // Also allow revealing from 'hidden' by pulling down while already at the top of the scroll container,
  // and auto-tuck 'peek' back to 'hidden' when scrolling to read messages.
  useEffect(() => {
    if (!enabled) return undefined;
    const scroller = scrollRef?.current;
    if (!scroller) return undefined;
    let g = null;
    const startPull = (x, y) => {
      if (motionStateRef.current !== 'closed' || peekRef.current || scroller.scrollTop > 2) { g = null; return; }
      g = { x, y, consumed: false };
    };
    const movePull = (x, y) => {
      if (!g || g.consumed) return;
      const dx = x - g.x;
      const dy = y - g.y;
      if (Math.abs(dx) > Math.abs(dy) * 1.2 && Math.abs(dx) > 12) { g = null; return; }
      if (nextTopBarStage({ currentStage: 'hidden', action: 'pull_down', dy, scrollTop: scroller.scrollTop, fromTopZone: false }) === 'peek') {
        g.consumed = true;
        peekScrollTopRef.current = scroller.scrollTop;
        peekRef.current = true;
        setPeek((prev) => (prev ? prev : true));
      }
    };
    const onTouchStart = (e) => {
      if (e.touches?.length !== 1) { g = null; return; }
      startPull(e.touches[0].clientX, e.touches[0].clientY);
    };
    const onTouchMove = (e) => {
      if (e.touches?.length !== 1) return;
      movePull(e.touches[0].clientX, e.touches[0].clientY);
    };
    const onPointerDown = (e) => {
      if (e.pointerType === 'touch' || !e.isPrimary || (e.pointerType === 'mouse' && e.button !== 0)) return;
      startPull(e.clientX, e.clientY);
    };
    const onPointerMove = (e) => {
      if (e.pointerType === 'touch') return;
      movePull(e.clientX, e.clientY);
    };
    const clear = () => { g = null; };
    const onScroll = () => {
      if (peekRef.current && motionStateRef.current === 'closed' && Math.abs(scroller.scrollTop - peekScrollTopRef.current) >= TOP_BAR_SCROLL_DISMISS_PX) {
        peekRef.current = false;
        setPeek((prev) => (prev ? false : prev));
      }
    };
    scroller.addEventListener('touchstart', onTouchStart, { passive: true });
    scroller.addEventListener('touchmove', onTouchMove, { passive: true });
    scroller.addEventListener('touchend', clear, { passive: true });
    scroller.addEventListener('touchcancel', clear, { passive: true });
    scroller.addEventListener('pointerdown', onPointerDown, { passive: true });
    scroller.addEventListener('pointermove', onPointerMove, { passive: true });
    scroller.addEventListener('pointerup', clear, { passive: true });
    scroller.addEventListener('pointercancel', clear, { passive: true });
    scroller.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      scroller.removeEventListener('touchstart', onTouchStart);
      scroller.removeEventListener('touchmove', onTouchMove);
      scroller.removeEventListener('touchend', clear);
      scroller.removeEventListener('touchcancel', clear);
      scroller.removeEventListener('pointerdown', onPointerDown);
      scroller.removeEventListener('pointermove', onPointerMove);
      scroller.removeEventListener('pointerup', clear);
      scroller.removeEventListener('pointercancel', clear);
      scroller.removeEventListener('scroll', onScroll);
    };
  }, [enabled, scrollRef]);

  const open = enabled && state !== 'closed';
  const peeking = enabled && peek && state === 'closed';
  const stage = open ? 'open' : peeking ? 'peek' : 'hidden';
  usePanelDrag(barRef, motionRef, { axis: 'y', enabled: enabled && state === 'open', attached: enabled });
  // a tap (no drag) on the revealed pill pops it; the click left over from a drag is ignored
  const onHandleClick = useCallback(e => {
    if (e.currentTarget.dataset.dragged) { delete e.currentTarget.dataset.dragged; return; }
    show();
  }, [show]);
  // tapping the reading area below the top zone dismisses the peek pill cleanly
  const onBodyPointerDown = useCallback(e => {
    if (!peekRef.current || motionStateRef.current !== 'closed') return;
    if (e.clientY > topBarSafeTop() + 56) conceal();
  }, [conceal]);
  return {
    barRef, handleRef, bubbleRef, ringRef, revealZoneRef,
    open, settled: enabled && state === 'open', peek: peeking, stage,
    show, hide, reveal, conceal, onHandleClick, onBodyPointerDown,
  };
}
