// Tracks live getUserMedia / getDisplayMedia tracks and notifies Rust via
// window.__pingilot._post('media', { capturing }) so background audio/video
// calls are never suspended or unloaded. SPEC: "Permissions, navigation and user agent".
(() => {
  'use strict';
  const bridge = window.__pingilot;
  if (!bridge || window.__pingilotMediaWrapped) return;
  window.__pingilotMediaWrapped = true;

  const activeTracks = new Set();
  let capturing = false;

  const sync = () => {
    const next = activeTracks.size > 0;
    if (next !== capturing) {
      capturing = next;
      bridge._post('media', { capturing });
    }
  };

  const watchTrack = (track) => {
    if (!track || activeTracks.has(track)) return;
    activeTracks.add(track);
    const done = () => {
      if (activeTracks.delete(track)) sync();
    };
    if (typeof track.addEventListener === 'function') {
      track.addEventListener('ended', done, { once: true });
    }
    if (typeof track.stop === 'function') {
      const origStop = track.stop.bind(track);
      track.stop = (...args) => {
        const res = origStop(...args);
        done();
        return res;
      };
    }
  };

  const watchStream = (stream) => {
    if (stream && typeof stream.getTracks === 'function') {
      for (const track of stream.getTracks()) {
        watchTrack(track);
      }
      sync();
    }
    return stream;
  };

  const md = typeof navigator !== 'undefined' ? navigator.mediaDevices : null;
  if (!md) return;

  for (const method of ['getUserMedia', 'getDisplayMedia']) {
    const orig = md[method];
    if (typeof orig === 'function') {
      md[method] = (...args) => Promise.resolve(orig.apply(md, args)).then(watchStream);
    }
  }
})();
