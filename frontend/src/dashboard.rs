// SPDX-License-Identifier: Apache-2.0
//! Pure logic for the management dashboards (FE-05): the world
//! map's projection, the traffic charts' scaling and
//! downsampling, and the parsing of the loosely-typed device
//! fields the connectivity view presents.
//!
//! Everything here is a pure function over plain values so the
//! geometry and arithmetic are unit-tested on the host; the
//! Dioxus screens in [`crate::app`] only fetch and render.
//!
//! Map approach: a self-contained equirectangular projection
//! (longitude/latitude mapped linearly onto the plot) with a
//! graticule and device markers. No third-party tile service is
//! contacted and no coastline dataset is bundled — the plot is
//! an honest coordinate plot, not a basemap. Charts are inline
//! SVG polylines generated from the scaled points; no JavaScript
//! charting library is involved.

use serde_json::Value;

/// Validates a device document's `coords` field
/// (`[latitude, longitude]`, the fork's order — its registration
/// default is Madrid, `[40.416775, -3.703790]`).
///
/// Returns the `(latitude, longitude)` pair only when the value
/// is exactly two finite numbers inside the geographic ranges;
/// anything else is "no coordinates", and the caller lists the
/// device instead of plotting it.
pub fn valid_coords(coords: Option<&[f64]>) -> Option<(f64, f64)> {
    let [latitude, longitude] = coords? else {
        return None;
    };
    let (latitude, longitude) = (*latitude, *longitude);
    if !latitude.is_finite() || !longitude.is_finite() {
        return None;
    }
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return None;
    }
    Some((latitude, longitude))
}

/// Equirectangular projection of `(latitude, longitude)` onto a
/// `width` × `height` plot: longitude −180..=180 maps left to
/// right, latitude 90..=−90 maps top to bottom. Inputs outside
/// the geographic ranges are clamped to the plot edge (callers
/// validate with [`valid_coords`] first; clamping keeps a stray
/// value visible at the edge instead of off-plot).
pub fn project(latitude: f64, longitude: f64, width: f64, height: f64) -> (f64, f64) {
    let x = (longitude.clamp(-180.0, 180.0) + 180.0) / 360.0 * width;
    let y = (90.0 - latitude.clamp(-90.0, 90.0)) / 180.0 * height;
    (x, y)
}

/// One traffic sample: a timestamp and the receive/transmit
/// rates at it. Rates are bytes per second for the BPS chart
/// (the backend's `rx_bps`/`tx_bps` are byte rates despite the
/// name — the fork aggregates them as `totalBytesPerSecond`)
/// and packets per second for the PPS chart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrafficPoint {
    /// Sample time (Unix seconds).
    pub time: i64,
    /// Receive rate.
    pub rx: f64,
    /// Transmit rate.
    pub tx: f64,
}

/// Merges per-device series into one aggregate series: samples
/// sharing a timestamp are summed, the result is sorted by time.
/// Non-finite or negative rates are treated as zero (a counter
/// reset can produce a negative rate server-side; plotting it
/// below the axis would misrepresent the traffic).
pub fn aggregate_series(series: &[Vec<TrafficPoint>]) -> Vec<TrafficPoint> {
    let mut merged: Vec<TrafficPoint> = Vec::new();
    for point in series.iter().flatten() {
        let rx = sanitize(point.rx);
        let tx = sanitize(point.tx);
        match merged
            .iter_mut()
            .find(|existing| existing.time == point.time)
        {
            Some(existing) => {
                existing.rx += rx;
                existing.tx += tx;
            }
            None => merged.push(TrafficPoint {
                time: point.time,
                rx,
                tx,
            }),
        }
    }
    merged.sort_by_key(|point| point.time);
    merged
}

fn sanitize(rate: f64) -> f64 {
    if rate.is_finite() && rate > 0.0 {
        rate
    } else {
        0.0
    }
}

/// Downsamples a series to at most `max_points` points by
/// averaging consecutive buckets (rates average; the bucket's
/// timestamp is its first sample's). A series already within
/// the budget is returned unchanged. `max_points` of zero
/// yields an empty series.
pub fn downsample(points: &[TrafficPoint], max_points: usize) -> Vec<TrafficPoint> {
    if max_points == 0 {
        return Vec::new();
    }
    if points.len() <= max_points {
        return points.to_vec();
    }
    let bucket = points.len().div_ceil(max_points);
    points
        .chunks(bucket)
        .map(|chunk| {
            let count = chunk.len() as f64;
            TrafficPoint {
                time: chunk[0].time,
                rx: chunk.iter().map(|point| point.rx).sum::<f64>() / count,
                tx: chunk.iter().map(|point| point.tx).sum::<f64>() / count,
            }
        })
        .collect()
}

/// The smallest "nice" axis maximum (1, 2 or 5 × 10ⁿ) that is
/// at least `value`. Zero, negative or non-finite input yields
/// 1, so an all-zero series still gets a drawable axis.
pub fn nice_max(value: f64) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        return 1.0;
    }
    let magnitude = 10f64.powf(value.log10().floor());
    for step in [1.0, 2.0, 5.0, 10.0] {
        if value <= step * magnitude {
            return step * magnitude;
        }
    }
    10.0 * magnitude
}

/// Evenly spaced axis ticks from 0 to `max` inclusive
/// (`count` intervals). A non-positive `max` or `count` yields
/// just `[0.0]`.
pub fn axis_ticks(max: f64, count: usize) -> Vec<f64> {
    if !max.is_finite() || max <= 0.0 || count == 0 {
        return vec![0.0];
    }
    (0..=count)
        .map(|index| max * index as f64 / count as f64)
        .collect()
}

/// Plot geometry for one chart: the drawing area inside the
/// axis labels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartArea {
    /// Total SVG width.
    pub width: f64,
    /// Total SVG height.
    pub height: f64,
    /// Left padding (y-axis labels).
    pub pad_left: f64,
    /// Right padding.
    pub pad_right: f64,
    /// Top padding.
    pub pad_top: f64,
    /// Bottom padding (x-axis labels).
    pub pad_bottom: f64,
}

impl ChartArea {
    /// The x coordinate of the plot's left edge.
    pub fn left(&self) -> f64 {
        self.pad_left
    }

    /// The x coordinate of the plot's right edge.
    pub fn right(&self) -> f64 {
        self.width - self.pad_right
    }

    /// The y coordinate of the plot's top edge.
    pub fn top(&self) -> f64 {
        self.pad_top
    }

    /// The y coordinate of the plot's bottom edge (the x axis).
    pub fn bottom(&self) -> f64 {
        self.height - self.pad_bottom
    }

    /// The y coordinate for a rate value on a `0..=y_max` axis,
    /// clamped into the plot.
    pub fn y(&self, value: f64, y_max: f64) -> f64 {
        let fraction = if y_max > 0.0 {
            (value / y_max).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.bottom() - fraction * (self.bottom() - self.top())
    }
}

/// Builds the SVG `points` attribute for one rate line
/// (`rx` when `receive`, else `tx`) over `points`, scaled into
/// `area` with the y axis running `0..=y_max`. The x axis spans
/// the series' time range; a single sample (or several sharing
/// one timestamp) is centred horizontally. An empty series
/// yields an empty string.
pub fn polyline_points(
    points: &[TrafficPoint],
    receive: bool,
    area: &ChartArea,
    y_max: f64,
) -> String {
    if points.is_empty() {
        return String::new();
    }
    let start = points.iter().map(|point| point.time).min().unwrap_or(0);
    let end = points.iter().map(|point| point.time).max().unwrap_or(0);
    let span = (end - start) as f64;
    points
        .iter()
        .map(|point| {
            let x = if span > 0.0 {
                area.left() + (point.time - start) as f64 / span * (area.right() - area.left())
            } else {
                (area.left() + area.right()) / 2.0
            };
            let value = if receive { point.rx } else { point.tx };
            format!("{x:.1},{:.1}", area.y(value, y_max))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Formats a byte rate for axis labels and legends
/// (`512 B/s`, `1.5 KiB/s`, `2.3 MiB/s`, …).
pub fn format_byte_rate(rate: f64) -> String {
    format_rate(rate, &["B/s", "KiB/s", "MiB/s", "GiB/s", "TiB/s"])
}

/// Formats a packet rate for axis labels and legends
/// (`512 pps`, `1.5 Kpps`, …).
pub fn format_packet_rate(rate: f64) -> String {
    format_rate(rate, &["pps", "Kpps", "Mpps", "Gpps", "Tpps"])
}

fn format_rate(rate: f64, units: &[&str]) -> String {
    let mut value = sanitize(rate);
    let mut unit = units[0];
    for next in &units[1..] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    if value >= 100.0 || value.fract() == 0.0 {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}")
    }
}

/// Formats a Unix timestamp as `HH:MM` (UTC) for x-axis labels.
/// The dashboards present stored statistics whose timestamps
/// are Unix seconds; UTC keeps the label honest without a
/// timezone database in the client.
pub fn format_time_hhmm(time: i64) -> String {
    let day = time.rem_euclid(86_400);
    format!("{:02}:{:02}", day / 3600, (day % 3600) / 60)
}

/// The internet-access state of one device document, for the
/// connectivity view: the per-interface `internetAccess`
/// values the link monitor reports (booleans in the agent's
/// interface report, `"yes"`/`"no"` once the backend has
/// normalised them onto the record). `None` when no interface
/// carries the field — presented as unknown, never guessed.
pub fn internet_access(device: &Value) -> Option<bool> {
    let interfaces = device.get("interfaces")?.as_array()?;
    let mut seen = false;
    for interface in interfaces {
        match interface.get("internetAccess") {
            Some(Value::Bool(true)) => return Some(true),
            Some(Value::String(text)) if text == "yes" => return Some(true),
            Some(Value::Bool(false)) => seen = true,
            Some(Value::String(text)) if text == "no" => seen = true,
            _ => {}
        }
    }
    seen.then_some(false)
}

/// A one-line healing summary from a device document's
/// mirrored `healing` state (ED-17, retained by the
/// backend's statistics conversion since patch 90):
/// how many policies the engine tracks and what its
/// most recent audit event did. `None` when the device
/// has never reported healing state — presented as
/// unknown, never as "healthy".
pub fn healing_summary(device: &Value) -> Option<String> {
    let healing = device.get("healing")?;
    let policies = healing
        .get("policies")
        .and_then(Value::as_object)
        .map(|policies| policies.len())
        .unwrap_or(0);
    let events = healing.get("events").and_then(Value::as_array);
    let last = events.and_then(|events| events.last());
    Some(match last {
        Some(event) => {
            let action = event.get("action").and_then(Value::as_str).unwrap_or("?");
            let outcome = event.get("outcome").and_then(Value::as_str).unwrap_or("?");
            format!("{policies} policies; last {action}: {outcome}")
        }
        None => format!("{policies} policies; no actions yet"),
    })
}

/// A tunnel endpoint's display name from its free-form endpoint
/// document: the embedded device name when present, else the
/// endpoint's identifier, else an em dash.
pub fn endpoint_name(endpoint: Option<&Value>) -> String {
    let Some(endpoint) = endpoint else {
        return "—".to_string();
    };
    for key in ["name", "hostname", "_id", "id", "device"] {
        if let Some(text) = endpoint.get(key).and_then(Value::as_str) {
            if !text.is_empty() {
                return text.to_string();
            }
        }
    }
    "—".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn coords_validation_accepts_only_geographic_pairs() {
        assert_eq!(valid_coords(Some(&[35.68, 139.69])), Some((35.68, 139.69)));
        assert_eq!(valid_coords(Some(&[90.0, 180.0])), Some((90.0, 180.0)));
        assert_eq!(valid_coords(Some(&[-90.0, -180.0])), Some((-90.0, -180.0)));
        assert_eq!(valid_coords(None), None);
        assert_eq!(valid_coords(Some(&[])), None);
        assert_eq!(valid_coords(Some(&[35.68])), None);
        assert_eq!(valid_coords(Some(&[35.68, 139.69, 1.0])), None);
        assert_eq!(valid_coords(Some(&[91.0, 0.0])), None);
        assert_eq!(valid_coords(Some(&[0.0, 181.0])), None);
        assert_eq!(valid_coords(Some(&[f64::NAN, 0.0])), None);
        assert_eq!(valid_coords(Some(&[0.0, f64::INFINITY])), None);
    }

    #[test]
    fn projection_maps_corners_and_centre() {
        assert_eq!(project(90.0, -180.0, 720.0, 360.0), (0.0, 0.0));
        assert_eq!(project(-90.0, 180.0, 720.0, 360.0), (720.0, 360.0));
        assert_eq!(project(0.0, 0.0, 720.0, 360.0), (360.0, 180.0));
        // Tokyo (35.68, 139.69) lands in the north-east quadrant.
        let (x, y) = project(35.68, 139.69, 720.0, 360.0);
        assert!(x > 600.0 && x < 660.0, "x={x}");
        assert!(y > 100.0 && y < 120.0, "y={y}");
        // Out-of-range input clamps to the edge.
        assert_eq!(project(120.0, 270.0, 720.0, 360.0), (720.0, 0.0));
    }

    fn point(time: i64, rx: f64, tx: f64) -> TrafficPoint {
        TrafficPoint { time, rx, tx }
    }

    #[test]
    fn aggregate_sums_shared_timestamps_and_sorts() {
        let merged = aggregate_series(&[
            vec![point(20, 1.0, 2.0), point(10, 3.0, 4.0)],
            vec![point(20, 10.0, 20.0), point(30, -5.0, f64::NAN)],
            vec![],
        ]);
        assert_eq!(
            merged,
            vec![
                point(10, 3.0, 4.0),
                point(20, 11.0, 22.0),
                point(30, 0.0, 0.0),
            ]
        );
        assert!(aggregate_series(&[]).is_empty());
    }

    #[test]
    fn downsample_averages_buckets_within_budget() {
        let points: Vec<TrafficPoint> = (0..10)
            .map(|index| point(index * 60, index as f64, (index * 2) as f64))
            .collect();
        assert_eq!(downsample(&points, 10), points);
        assert_eq!(downsample(&points, 20), points);
        let sampled = downsample(&points, 3);
        assert_eq!(sampled.len(), 3);
        // Buckets of 4, 4, 2: rx averages 1.5, 5.5, 8.5.
        assert_eq!(sampled[0], point(0, 1.5, 3.0));
        assert_eq!(sampled[1], point(240, 5.5, 11.0));
        assert_eq!(sampled[2], point(480, 8.5, 17.0));
        assert!(downsample(&points, 0).is_empty());
        assert!(downsample(&[], 5).is_empty());
    }

    #[test]
    fn nice_max_rounds_up_to_1_2_5_steps() {
        assert_eq!(nice_max(0.0), 1.0);
        assert_eq!(nice_max(-3.0), 1.0);
        assert_eq!(nice_max(f64::NAN), 1.0);
        assert_eq!(nice_max(0.4), 0.5);
        assert_eq!(nice_max(1.0), 1.0);
        assert_eq!(nice_max(1.1), 2.0);
        assert_eq!(nice_max(4.9), 5.0);
        assert_eq!(nice_max(5.1), 10.0);
        assert_eq!(nice_max(9_999.0), 10_000.0);
        assert_eq!(nice_max(1_500_000.0), 2_000_000.0);
    }

    #[test]
    fn axis_ticks_span_the_range() {
        assert_eq!(axis_ticks(100.0, 4), vec![0.0, 25.0, 50.0, 75.0, 100.0]);
        assert_eq!(axis_ticks(0.0, 4), vec![0.0]);
        assert_eq!(axis_ticks(100.0, 0), vec![0.0]);
    }

    #[test]
    fn polyline_scales_into_the_plot_area() {
        let area = ChartArea {
            width: 200.0,
            height: 100.0,
            pad_left: 40.0,
            pad_right: 10.0,
            pad_top: 10.0,
            pad_bottom: 20.0,
        };
        let points = vec![point(0, 0.0, 50.0), point(60, 100.0, 50.0)];
        // rx: bottom-left to top-right of the plot area.
        assert_eq!(
            polyline_points(&points, true, &area, 100.0),
            "40.0,80.0 190.0,10.0"
        );
        // tx is flat at half height.
        assert_eq!(
            polyline_points(&points, false, &area, 100.0),
            "40.0,45.0 190.0,45.0"
        );
        // A single sample is centred; an empty series is empty.
        assert_eq!(
            polyline_points(&[point(7, 100.0, 0.0)], true, &area, 100.0),
            "115.0,10.0"
        );
        assert_eq!(polyline_points(&[], true, &area, 100.0), "");
        // Values above the axis clamp to the top edge.
        assert_eq!(
            polyline_points(&[point(0, 500.0, 0.0)], true, &area, 100.0),
            "115.0,10.0"
        );
    }

    #[test]
    fn rate_and_time_formatting() {
        assert_eq!(format_byte_rate(0.0), "0 B/s");
        assert_eq!(format_byte_rate(512.0), "512 B/s");
        assert_eq!(format_byte_rate(1536.0), "1.5 KiB/s");
        assert_eq!(format_byte_rate(2.3 * 1024.0 * 1024.0), "2.3 MiB/s");
        assert_eq!(format_byte_rate(-1.0), "0 B/s");
        assert_eq!(format_packet_rate(999.0), "999 pps");
        assert_eq!(format_packet_rate(1500.0), "1.5 Kpps");
        assert_eq!(format_time_hhmm(0), "00:00");
        assert_eq!(format_time_hhmm(3_661), "01:01");
        assert_eq!(format_time_hhmm(86_399), "23:59");
        assert_eq!(format_time_hhmm(-60), "23:59");
    }

    #[test]
    fn internet_access_reads_interface_reports() {
        assert_eq!(internet_access(&json!({})), None);
        assert_eq!(internet_access(&json!({"interfaces": []})), None);
        assert_eq!(
            internet_access(&json!({"interfaces": [{"internetAccess": true}]})),
            Some(true)
        );
        assert_eq!(
            internet_access(&json!({"interfaces": [{"internetAccess": "yes"}]})),
            Some(true)
        );
        assert_eq!(
            internet_access(&json!({"interfaces": [{"internetAccess": false}, {}]})),
            Some(false)
        );
        assert_eq!(
            internet_access(&json!({"interfaces": [{"internetAccess": "no"}]})),
            Some(false)
        );
        // Any up interface wins over down ones.
        assert_eq!(
            internet_access(
                &json!({"interfaces": [{"internetAccess": "no"}, {"internetAccess": "yes"}]})
            ),
            Some(true)
        );
        // The unreported empty string is unknown, not down.
        assert_eq!(
            internet_access(&json!({"interfaces": [{"internetAccess": ""}]})),
            None
        );
    }

    #[test]
    fn healing_summary_reads_mirrored_state() {
        assert_eq!(healing_summary(&json!({})), None);
        assert_eq!(
            healing_summary(&json!({"healing": {"policies": {}, "events": []}})),
            Some("0 policies; no actions yet".to_string())
        );
        assert_eq!(
            healing_summary(&json!({"healing": {
                "policies": {"p1": {}, "p2": {}},
                "events": [
                    {"action": "report", "outcome": "recorded"},
                    {"action": "restart-tunnel", "outcome": "restarted"},
                ],
            }})),
            Some("2 policies; last restart-tunnel: restarted".to_string())
        );
    }

    #[test]
    fn endpoint_name_prefers_human_fields() {
        assert_eq!(endpoint_name(None), "—");
        assert_eq!(endpoint_name(Some(&json!({"name": "edge-1"}))), "edge-1");
        assert_eq!(
            endpoint_name(Some(&json!({"hostname": "edge-1.local", "_id": "x"}))),
            "edge-1.local"
        );
        assert_eq!(endpoint_name(Some(&json!({"_id": "abc"}))), "abc");
        assert_eq!(endpoint_name(Some(&json!({}))), "—");
        assert_eq!(endpoint_name(Some(&json!({"name": ""}))), "—");
    }
}
