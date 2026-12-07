// Arbitration policy for the compatibility page.
//
// This mirrors the two reclassification rules in
// tools/ares-nes-accuracy/build_shortfall.py:
//   * ares-outlier -> effective 100.0
//   * unko-wins    -> effective 100.0 only when at least two independent
//                     renderers agree with unko at >= 99.9
// The raw ares value is never rewritten; the page only displays the
// effective score alongside it.
//
// Loaded as a classic script (sets globalThis.UnkoAccuracyPolicy) and as a
// CommonJS module (module.exports) so Node can check parity with the audit.
(function (root, factory) {
  const policy = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = policy;
  } else {
    root.UnkoAccuracyPolicy = policy;
  }
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  // Engines whose unko-vs-engine agreement is recorded on an arbitration object.
  const ARBITRATION_ENGINES = ["ares", "mesen", "fceux", "mednafen", "nestopia"];
  // 'unko-wins' alone is not enough: two independent agreeing renderers are
  // required, using the same 99.9 bar as the ares-outlier rule.
  const UNKO_WINS_CONFIRMATIONS = 2;
  const ARBITRATION_BAR = 99.9;

  function isPlainObject(value) {
    return value !== null && typeof value === "object" && !Array.isArray(value);
  }

  function verdict(record) {
    if (!isPlainObject(record)) return null;
    const arbitration = record.arbitration;
    if (!isPlainObject(arbitration)) return null;
    return arbitration.verdict ?? null;
  }

  function unkoWinsReclassified(record) {
    if (verdict(record) !== "unko-wins") return false;
    const arbitration = record.arbitration;
    let confirmed = 0;
    for (const engine of ARBITRATION_ENGINES) {
      const value = arbitration[engine];
      // Booleans are not numbers here, and NaN/Infinity never count.
      if (typeof value === "number" && Number.isFinite(value) && value >= ARBITRATION_BAR) {
        confirmed += 1;
      }
    }
    return confirmed >= UNKO_WINS_CONFIRMATIONS;
  }

  function arbitrated(record) {
    if (!isPlainObject(record)) return null;
    if (record.status !== "ok") return null;
    if (verdict(record) === "ares-outlier") {
      return { score: 100.0, source: "ares-outlier" };
    }
    if (unkoWinsReclassified(record)) {
      return { score: 100.0, source: "unko-wins" };
    }
    return null;
  }

  function effectiveScore(record, rawScore) {
    const result = arbitrated(record);
    return result ? result.score : rawScore;
  }

  return {
    ARBITRATION_ENGINES,
    UNKO_WINS_CONFIRMATIONS,
    ARBITRATION_BAR,
    verdict,
    unkoWinsReclassified,
    arbitrated,
    effectiveScore,
  };
});
