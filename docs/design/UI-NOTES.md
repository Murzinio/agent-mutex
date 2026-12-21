# UI visual and verification notes

The comparison images in `ui-screenshots/reference/compare-*.png` put the original mockup on the left and the implemented dev mock on the right. Both were captured in the same browser at 400 CSS pixels wide, 850 CSS pixels high, and device scale 2 (800 × 1700 pixels per side). The original preview PNGs use a wider canvas, so the HTML mockups were rendered again for a fair comparison.

The layouts, typography, colors, borders and spacing match the four state studies. The added **Notify when granted** row is intentional and accepted; it moves the hint down. The mock uses live timestamps and the browser locale, so clock text, elapsed seconds, and the sample held-state queue duration differ from the static studies. The long queue scrolls after 254 CSS pixels. Toast and error notices are additional functional states.

Actual tray legibility, secondary-display touch, Windows forced colors, screen readers and off-screen recovery still require manual checks.
