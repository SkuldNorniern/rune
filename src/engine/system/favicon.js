// Sends the page's icon to Rune as 32x32 RGBA, decoded by the engine
// itself. Runs again when the page changes its icon links.
(() => {
  if (window.top !== window || !window.ipc) return;
  const SIZE = 32;
  let last = "";
  const send = () => {
    const links = Array.from(document.querySelectorAll('link[rel~="icon" i]'));
    const pick =
      links.find((l) => /\b32x32\b/.test(l.getAttribute("sizes") || "")) ||
      links[links.length - 1];
    const href = pick
      ? pick.href
      : location.protocol.startsWith("http")
        ? location.origin + "/favicon.ico"
        : "";
    if (!href || href === last) return;
    last = href;
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      try {
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = SIZE;
        const g = canvas.getContext("2d");
        g.drawImage(img, 0, 0, SIZE, SIZE);
        const data = g.getImageData(0, 0, SIZE, SIZE).data;
        let hex = "";
        for (let i = 0; i < data.length; i++) {
          hex += (data[i] < 16 ? "0" : "") + data[i].toString(16);
        }
        window.ipc.postMessage("rune-favicon " + SIZE + " " + SIZE + " " + hex);
      } catch (e) {
        // A cross-origin icon without CORS taints the canvas; keep the tile.
      }
    };
    img.src = href;
  };
  const watch = () => {
    send();
    if (document.head) {
      new MutationObserver(send).observe(document.head, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ["href", "rel"],
      });
    }
  };
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", watch);
  } else {
    watch();
  }
})();
