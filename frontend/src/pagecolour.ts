// The phone app paints the strips around the page (the status and gesture bars) itself, so it is told the page's
// colour. It does nothing anywhere else.
export function syncPageColour(): void {
  const native = (window as unknown as { GlossaAndroid?: { pageColour?(r: number, g: number, b: number): void } }).GlossaAndroid;
  if (!native?.pageColour || !document.body) return;
  const rgb = getComputedStyle(document.body).backgroundColor.match(/\d+/g);
  if (rgb) native.pageColour(Number(rgb[0]), Number(rgb[1]), Number(rgb[2]));
}
