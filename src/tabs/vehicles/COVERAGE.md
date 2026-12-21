# Vehicle workshop coverage

This inventory covers the Vehicles and spawner options in the local reference. Other tabs such as Display, Teleport and World are outside this change. The links follow Bring Last Vehicle. Existing favorites, labels and settings stay in place; the removed Last Vehicle Lock tool and its tokens are skipped.

| Feature | Before | Plan and result |
|---|---|---|
| Model browser, spawn by category, spawn seated | Yes | Kept |
| Repair, flip, wash, emergency stop | Yes | Kept |
| Doors, indicators, lights, engine, engine kept running | Yes | Kept |
| Continuous cleaning and repair, gravity override | Yes | Kept |
| Invulnerability and cosmetic damage prevention | Combined | Kept No Vehicle Damage, including damage and tyre flags where available |
| Bring back last vehicle | Yes | Kept |
| Lock last vehicle | Current only | Removed (broken): Last Vehicle Lock row/native route removed; current vehicle Lock Doors remains |
| Delete vehicle | No | Added current vehicle deletion, skipping mission entities |
| Destroy previous vehicle | No | Added for a non-mission vehicle while on foot |
| Repaint, rotating paint | No | Added body and accent choices, timed body palette. Validate normalized floats and private writable storage, verify RGB and request component refresh |
| Neon lights | No | Added palette, off and four individual strip choices on compatible models |
| Livery, extras | No | Added 16 design indices and individual or combined parts changes with readback. Model support varies |
| Dirt | Wash only | Added dirt application and a cabin light choice |
| Fill tank, unlimited fuel | No | Added validated tank fill and periodic refill |
| Start without key, unlimited nitrous | No | Skipped both. No independent verified setter in the local metadata |
| Maximum performance, upgraded spawns | No | Added power multiplier for current and newly spawned vehicles. No permanent parts installation |
| Speed boost, horn acceleration | No | Added bounded forward speed changes and speed limit selection |
| Drift | No | Added grip control |
| Tyre protection | Combined | Added independent burst flag control |
| Seat belt, bike retention | No | Added ped flag and knock-off choices |
| Drive to waypoint and cancel | No | Added driver-only speed choices and Stop for the same ped and vehicle that requested a route |
| Persistent ownership | No | Added read-only `Inspect Garage (read-only)` and two-step confirmed `Make It Mine (changes save)`. Every direct RVA is gated by a 64-byte FNV-1a code fingerprint against build 1.0.2.1; any mismatch keeps the row Not Available and logs the failed routine. When no active personal car exists, a new record is created directly with zero drops; when an existing active car must move to a garage, we first create and verify (item-table readback of metadata and child parts) the parked copy in a free garage spot before ever dropping the old active record. Refuses on foot, non-driver, mission vehicles, already-active cars, unknown models, or full garages without writing. |
| Tracker removal | No | Skipped. No verified item identification without a broad runtime heap scan |
| Plate editing | No | Skipped. No verified text setter |

New controls are session-only except `Make It Mine (changes save)`, which modifies the story inventory and save. Choices show the selected command. Use left or right and press Enter to apply. Body, accent and underglow palette choices apply immediately. Switches apply immediately. A logged native dispatch does not verify a visual or persistent effect.

## How to test Ownership safely

1. **Back up your save** before opening Vehicles › Ownership. Keep autosave off or work on a disposable copy.
2. **Inspect Garage (read-only) first**: press `Inspect Garage (read-only)` and check `ModMenu.log` for the character (`Jason`/`Lucia`), active car record (`slot`, `type`, `model`, `active`, `car_id`, `record`), every `garage_<n>` entry, and `free_garage_spots`. Verify the numbers match your real garage before doing any write.
3. **Verify refusal gates**: test `Make It Mine (changes save)` on foot (confirm prompt arms on first press, second press within 3 s refuses with zero writes), as a passenger, and in a mission vehicle; also verify pressing once and waiting >3 s or moving away cancels the prompt.
4. **Make It Mine on a cheap spawned car**: spawn a disposable car (e.g. a common street/catalog car), get in the driver seat, press `Make It Mine (changes save)` twice within 3 s, and inspect `ModMenu.log` for `preflight` → `park_copy_commit` → `park_copy_meta` → `park_verify_readback ok=true` → `drop_old_commit` → `new_active_commit` → `new_active_verify ok=true` → `finalize_natives ok=true`.
5. **Save, reload, and check garage**: save to a test slot, reload that save, confirm the new car is your active personal vehicle, and check your garage (and run `Inspect Garage (read-only)` again) to verify your previous active car is safely parked in the garage spot.

## Live checks in risk order

No game session was started or modified. Direct calls depend on build 1.0.2.1 and checked 64-byte function fingerprints. An ABI mismatch or unexpected component layout could still crash the game. Use a backed-up save and disposable spawned vehicles away from missions.

1. Confirm `Inspect Garage (read-only)` logs your character, active car, garage slots, and free spots cleanly with no writes. Test `Make It Mine (changes save)` only on a backed-up save using the safe checklist above. Check session flags individually and test delete/destroy only on disposable vehicles.
2. Check both paint channels, cycling, individual neon strips, design and extras on supported and unsupported models. Compare logs with visible changes. Check for visual resets after leaving and returning.
3. Check refilling partially used tanks, periodic refill, switching vehicles, disabling, and a model without fuel. Check grip on and off.
4. Test waypoint driving at low speed, cancellation, missing waypoint and passenger seat. Confirm horn boost stops, limits reset and maximum power applies on spawn.
5. Check belt, bike falls and tyre protection alongside No Vehicle Damage. Check each explicit action produces one log and continuous effects stay quiet.

## Offline verification

Branch `feat/ownership` from main `036f7aa`. Tests passed 172, failed 0, ignored 1 (includes static 64-byte fingerprint mismatch checks, two-step confirm arm/confirm/timeout/cancel flow, no-free-spot refusal, on-foot/mission/already-active refusal, copy-readback-before-drop ordering, and no-drop path when no old active car exists). Search and Favorites cover all seven pages and 32 workshop rows including `Inspect Garage (read-only)` and `Make It Mine (changes save)`. Bright and dark previews (keyboard + controller pad, including the armed confirm prompt) inspected in `shots-out/vehicles-ownership*.png`. Release output is `target-ow/release/ModMenu.dll` with SHA-256 `21607D4F51C1E720D51D56203749F96C86B5CEA95693CAA4DC4E7281F761961C`.
