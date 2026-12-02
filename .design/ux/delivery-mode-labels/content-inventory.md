# Delivery mode labels — content inventory

| ID | Information | Source | Journey | Enables decision/action | Keep? | Reason |
|---|---|---|---|---|---|---|
| I1 | Active mode name | `project.deliveryMode` via `delivery.shown` | J1–J3 | Knows which delivery applies | Yes | The setting itself |
| I2 | Alternative mode name | `DELIVERY_MODE_LABELS[other]` | J1–J3 | Knows what activation changes | Yes | Issue's core gap: the other option is invisible |
| I3 | Switch track and thumb | `data-mode` | J1–J3 | Reads the state at a glance | Yes | Redundant with I1 but cheap and directed by the goal |
| I4 | Pending `Saving…` line | `delivery.saving` | J2–J3 | Knows the save is in flight | Yes | Prevents double activation |
| I5 | Transient save note | `saveFeedback` | J2–J3 | Confirms persistence | Yes | Only positive confirmation |
| I6 | Refusal message | `delivery.error` | J2–J3 | Knows the save failed and why | Yes | Recovery |
| I7 | Availability reason | `deliveryModeAvailability.reason` | J4 | Knows why the row is disabled | Yes | Hard contract |
| I8 | Row tooltip naming the other mode | `title` | J1 | Nothing beyond I2 | Yes | Accessibility affordance, not visible content |

Removed candidates: none. Duplicate summaries: I3 duplicates I1's fact but is the
declared visual state; keep both.
