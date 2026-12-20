// Runs in the page. Players that use DRM must ask the browser for a key system (Widevine, PlayReady, FairPlay).
(() => {
  const P = Navigator.prototype, orig = P.requestMediaKeySystemAccess;
  if (!orig) return;
  P.requestMediaKeySystemAccess = function (keySystem) {
    try { window.postMessage({ __vg: 'eme', keySystem: String(keySystem) }, '*'); } catch {}
    return orig.apply(this, arguments);
  };
})();
