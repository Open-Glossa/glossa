// The order of the first screen's downloads (onboarding.ts): one at a time, so the first arrives soonest.

// downloadEach gets every item after one setup step, and returns those that did not arrive. One that
// fails does not stop the others.
export async function downloadEach(items: string[], setup: () => Promise<unknown>, get: (item: string) => Promise<unknown>): Promise<string[]> {
  try {
    await setup();
  } catch (e) {
    console.error("first Bible:", e);
    return items;
  }
  const failed: string[] = [];
  for (const item of items) {
    try {
      await get(item);
    } catch (e) {
      console.error("first Bible:", item, e);
      failed.push(item);
    }
  }
  return failed;
}
