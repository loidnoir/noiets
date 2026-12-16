---
name: The room between bells
description: Opening essay and cue sheet for the listening room.
tags: [exhibition, recording, draft, harbor, sound-design]
---
# The room between bells

At six the harbor rings twice. The first bell comes from the clock above the slipway. The second, softer and a little late, comes from a brick wall that hasn't had a clock in eighty years.

> Leave enough time for the wall to answer.
That's what Mara wrote on the back of the first tape box. For years I took it as a note about patience.

## A score for an empty room

| Cue | What you hear | Source | Hold |
| :-- | :------------ | :----: | ---: |
| 01 | Air in the stairwell | `SH-14` | 8 s |
| 02 | The clock, close up | `NP-03` | 12 s |
| 03 | Its reply across the water | `SP-17` | 6 s |
| 04 | A bicycle freewheeling home | `SH-21` | 24 s |

**First pass:** listen with your eyes shut. On the second pass, stand where the two floorboards change color. The bell stays put. The bicycle goes through you.

## How far away is the other clock?

The return is $\Delta t = 0.84\,\mathrm{s}$ behind the strike. Taking the speed of sound as $c = 343\,\mathrm{m/s}$ and allowing for the trip back, the distance to the reflecting wall is

$$
d = \frac{c\,\Delta t}{2} = \frac{343 \times 0.84}{2}\,\mathrm{m} \approx 144\,\mathrm{m}.
$$

On the survey map it's **146 metres**. The brass pin on the map marks the door, not the microphone. That accounts for most of the difference.

---

## Before the first audience

- [x] Walk the route with the caretaker.
- [ ] Check the four-channel loop from each seat.
  - [x] Move the near speaker off the window ledge.
  - [x] Take the rattle out of the left grille.
  - [ ] Test the bench nearest the door with the door open.
- [ ] Print the ~~explanation~~ **invitation** on the reverse of the ticket.

### Notes on the cut

The transfer has a little hiss and a great deal of life. The temptation is to remove both. Keep the raw file and make a cut list in samples, not rounded seconds.

```python
from itertools import accumulate

rate = 48_000
holds = [8, 12, 6, 24]
starts = accumulate(holds, initial=0)
for cue, second in enumerate(starts, 1):
    print(f"{cue:02}  {second * rate:>9,}")
```

1. Let the first eight seconds play at the level of the room.
2. Bring in the clock without a fade. The hammer is part of the note.
3. Wait for the last spoke of the bicycle wheel to go by.

## After closing

At half past seven the caretaker came up the steps with his keys in his hand. We were still sitting on the bench. He waited at the door until the last sound had gone, then tiptoed over and asked, *“Is it recording us?”*

It wasn't. I wish it had been.
