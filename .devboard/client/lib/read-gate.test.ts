import { expect, test } from "bun:test";

import { PAGE_READ_LIMIT, ReadGate } from "./read-gate";

/** Resolves the promise chains one admission starts, without a real timer. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 10; turn += 1) await Promise.resolve();
}

/** One read that records its start and stays pending until released. */
function heldRead(started: string[], held: Map<string, () => void>, name: string) {
  return () => {
    started.push(name);
    const { promise, resolve } = Promise.withResolvers<void>();
    held.set(name, resolve);
    return promise;
  };
}

test("a_gate_holds_its_limit_and_hands_each_freed_slot_to_the_next_read", async () => {
  const gate = new ReadGate(PAGE_READ_LIMIT);
  const started: string[] = [];
  const held = new Map<string, () => void>();
  const runs = ["a", "b", "c", "d", "e"].map((name) => gate.run(heldRead(started, held, name)));
  await settle();

  expect(started).toEqual(["a", "b", "c"]);
  expect(gate.inFlight).toBe(PAGE_READ_LIMIT);
  expect(gate.waiting).toBe(2);

  held.get("a")?.();
  await settle();
  expect(started).toEqual(["a", "b", "c", "d"]);
  expect(gate.inFlight).toBe(PAGE_READ_LIMIT);

  held.get("b")?.();
  await settle();
  expect(started).toEqual(["a", "b", "c", "d", "e"]);

  for (const release of held.values()) release();
  await Promise.all(runs);
  expect(gate.inFlight).toBe(0);
  expect(gate.waiting).toBe(0);
});

test("a_priority_read_is_served_before_a_queued_background_read", async () => {
  const gate = new ReadGate(1);
  const started: string[] = [];
  const held = new Map<string, () => void>();
  const first = gate.run(heldRead(started, held, "background-running"));
  await settle();
  const queued = gate.run(heldRead(started, held, "background-queued"));
  const document = gate.run(heldRead(started, held, "document"), { priority: true });
  await settle();
  expect(started).toEqual(["background-running"]);

  held.get("background-running")?.();
  await settle();
  expect(started).toEqual(["background-running", "document"]);

  held.get("document")?.();
  await settle();
  expect(started).toEqual(["background-running", "document", "background-queued"]);

  held.get("background-queued")?.();
  await Promise.all([first, queued, document]);
  expect(gate.inFlight).toBe(0);
});

test("a_failed_read_gives_its_slot_back", async () => {
  const gate = new ReadGate(1);

  await expect(
    gate.run(async () => {
      throw new Error("the read failed");
    }),
  ).rejects.toThrow("the read failed");
  expect(gate.inFlight).toBe(0);

  let ran = false;
  await gate.run(async () => {
    ran = true;
  });
  expect(ran).toBe(true);
  expect(gate.inFlight).toBe(0);
});
