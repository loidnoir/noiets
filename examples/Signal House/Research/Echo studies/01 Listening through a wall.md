---
name: Listening through a wall
tags: [acoustics, recording, research]
---
# Listening through a wall
We have two clocks and one bell. The clock on the quay runs fast by about three minutes a month. The clock on the recorder gains about a second a day. Neither matters much if we count **samples** instead of seconds.

## Two marks on a waveform
On the cleanest take the hammer lands at sample 83,104. There's a smaller, almost identical shape at 123,424. With a sampling rate of $f_s = 48{,}000\,\mathrm{Hz}$, the gap is

$$
\Delta t = \frac{n_2 - n_1}{f_s} = \frac{40{,}320}{48{,}000} = 0.84\,\mathrm{s}.
$$

Three people marked the start of the echo without comparing notes. All three picked a different spot. Good: we now have a useful way to talk about the uncertainty.

| Listener | First sample | Second sample | Difference |
| :------- | -----------: | :-----------: | ---------: |
| Kit      | 83,082       | 3123,515      | 40,433     |
| Jo       | 83,104       | 123,424       | 40,320     |
| Mara     | 83,115       | 123,318       | 40,203     |

## A check by ear
The echo on a flat wall is a little like a second photograph printed on the back of the first. If you move the prints until the edges line up, you can see which details the wall has lost.

For a pair of short signals, try the unnormalised cross-correlation at lag $k$:

$$
R_{xy}(k) = \sum_{i=0}^{N-1} x_i\,y_{i+k}
$$

Take samples outside the second signal to be zero. For a short clip we can write it directly:

```python
def match_at(x, y, k):
    return sum(a * y[i + k] for i, a in enumerate(x)
               if 0 <= i + k < len(y))

lags = range(39_000, 42_001)
best = max(lags, key=lambda k: match_at(strike, recording, k))
```

> The first time we did this, the strongest match was the bicycle.
Its little metal bell was a better clock than either of ours.

### What to keep

- [x] The three independent marks, not just their average.
- [ ] A short clip with the two strikes panned hard left and right.
  - [ ] Listen with the channels reversed.
  - [x] Check mono on the small kitchen radio.
- [ ] Record the same spot when the market stalls are up.

---

**Open question.** If the wall were covered in canvas for a day, how many people would notice the clock had stopped ringing twice?
