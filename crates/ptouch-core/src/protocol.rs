// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Huang Rui <vowstar@gmail.com>
// SPDX-FileCopyrightText: Dominic Radermacher and the ptouch-print contributors
//
// Portions derived from ptouch-print, licensed GPL-3.0-or-later:
// https://git.familie-radermacher.ch/linux/ptouch-print.git

//! Protocol command construction for Brother P-Touch printers.
//!
//! All functions in this module are pure -- they construct command byte
//! sequences as `Vec<u8>` without performing any I/O. The transport layer
//! is responsible for sending these commands to the printer.

use serde::{Deserialize, Serialize};

use crate::device::DeviceFlags;

/// Print quality mode.
///
/// On 360 dpi printers the head resolution is fixed at 360 dpi across the
/// tape, but the feed resolution along the tape can be doubled (high
/// resolution, 360x720) or halved (draft, 360x180). Physical label length
/// is preserved by duplicating or dropping raster lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintQuality {
    /// Normal 1:1 printing (e.g. 360x360 dpi).
    #[default]
    Standard,
    /// High resolution: double feed resolution (e.g. 360x720 dpi).
    /// Requires laminated TZe or HG tape.
    HighRes,
    /// Draft / high speed: half feed resolution (e.g. 360x180 dpi).
    Draft,
}

/// Construct the initialization sequence.
///
/// Sends 100 zero bytes followed by the ESC @ (initialize) command.
/// This resets the printer to a known state.
pub fn cmd_init() -> Vec<u8> {
    let mut buf = vec![0u8; 100];
    buf.push(0x1B); // ESC
    buf.push(0x40); // @
    buf
}

/// Construct the status request command.
///
/// Sends ESC i S to request a 32-byte status packet from the printer.
pub fn cmd_status_request() -> Vec<u8> {
    vec![0x1B, 0x69, 0x53]
}

/// Construct the automatic status notification command.
///
/// Brother encodes notification as zero and suppression as one. Keeping
/// notifications enabled lets the transport observe the printer's phase
/// changes without guessing from USB transfer completion or sleeping for a
/// model-specific amount of time.
pub fn cmd_auto_status_notification(enabled: bool) -> Vec<u8> {
    vec![0x1B, 0x69, 0x21, if enabled { 0x00 } else { 0x01 }]
}

/// Construct the raster start command.
///
/// For devices with FLAG_P700_INIT, uses "ESC i a 0x01" (switch to raster mode).
/// For other devices, uses "ESC i R 0x01" (standard raster start).
pub fn cmd_raster_start(flags: DeviceFlags) -> Vec<u8> {
    if flags.contains(DeviceFlags::P700_INIT) {
        vec![0x1B, 0x69, 0x61, 0x01]
    } else {
        vec![0x1B, 0x69, 0x52, 0x01]
    }
}

/// Construct the PackBits compression enable command.
///
/// Sends M 0x02 to enable PackBits compression for raster data.
pub fn cmd_enable_packbits() -> Vec<u8> {
    vec![0x4D, 0x02]
}

/// Construct a line feed command.
///
/// Sends 0x5A to advance one raster line without printing.
pub fn cmd_line_feed() -> Vec<u8> {
    vec![0x5A]
}

/// Construct a form feed command.
///
/// Sends 0x0C to end the current page.
pub fn cmd_form_feed() -> Vec<u8> {
    vec![0x0C]
}

/// Construct the finalize (end of print) command.
///
/// In eject mode, sends 0x1A to eject and cut the tape.
/// In chain mode, sends 0x0C (form feed), except for D460BT-type devices
/// which always use 0x1A.
pub fn cmd_finalize(chain_print: bool, flags: DeviceFlags) -> Vec<u8> {
    if chain_print && !flags.contains(DeviceFlags::D460BT_MAGIC) {
        vec![0x0C]
    } else {
        vec![0x1A]
    }
}

/// Construct the info command (ESC i z).
///
/// Sets media width and raster line count. Used by devices with
/// FLAG_USE_INFO_CMD.
///
/// Format: ESC i z 0x00 0x00 <width_mm> 0x00
///         <raster_lines as 4 LE bytes> <n9> 0x00
///
/// For D460BT devices, n9 is set to 0x02 to feed the last label properly.
pub fn cmd_info(media_width: u8, raster_lines: u32, flags: DeviceFlags) -> Vec<u8> {
    let mut buf = vec![0x1B, 0x69, 0x7A]; // ESC i z
    buf.push(0x00); // n1: quality flags
    buf.push(0x00); // n2: media type
    buf.push(media_width); // n3: media width
    buf.push(0x00); // n4
    buf.push((raster_lines & 0xFF) as u8); // n5: raster lines (LE)
    buf.push(((raster_lines >> 8) & 0xFF) as u8);
    buf.push(((raster_lines >> 16) & 0xFF) as u8);
    buf.push(((raster_lines >> 24) & 0xFF) as u8);
    // n9: D460BT feed control (0x02 to feed last label properly)
    buf.push(if flags.contains(DeviceFlags::D460BT_MAGIC) {
        0x02
    } else {
        0x00
    });
    buf.push(0x00); // n10
    buf
}

/// Construct the pre-cut on/off command.
///
/// Sends ESC i M followed by 0x40 (auto-cut on) or 0x00 (auto-cut off).
pub fn cmd_precut(enabled: bool) -> Vec<u8> {
    vec![0x1B, 0x69, 0x4D, if enabled { 0x40 } else { 0x00 }]
}

/// Construct the legacy print information command (ESC i c).
///
/// Used by the PT-9500PC generation of 360 dpi printers.
/// Byte values are verified with those the Windows driver sends.
/// The byte format is almost the same as ESC i z command documented for the PT-P900 series:
///
/// ESC i c {n1} {n2} {n3} {n4} {n5}
/// {n1}:   Valid flag: Specifies which values are valid
///         #define PI_KIND 0x02 // Media type
///         #define PI_WIDTH 0x04 // Media width
///         #define PI_LENGTH 0x08 // Media length
///         #define PI_QUALITY 0x40 // Priority given to print quality (Not used)
///         #define PI_RECOVER 0x80 // Printer recovery always on
/// {n2}:   Media type
///         Laminated/Non-laminated tape: 00h
///         High Grade tape: 09h (required for high-resolution and draft printing)
/// {n3}:   Media width (mm)
/// {n4}:   Media length (mm)
/// {n5}:   Unknown / Undocumented, Windows driver sets it to 0x01 only for high-res printing
pub fn cmd_legacy_info(media_width: u8, quality: PrintQuality) -> Vec<u8> {
    match quality {
        PrintQuality::Draft => vec![0x1B, 0x69, 0x63, 0x86, 0x09, media_width, 0x00, 0x00],
        PrintQuality::Standard => vec![0x1B, 0x69, 0x63, 0x84, 0x00, media_width, 0x00, 0x00],
        PrintQuality::HighRes => vec![0x1B, 0x69, 0x63, 0x86, 0x09, media_width, 0x00, 0x01],
    }
}

/// Construct the advanced mode command (ESC i K)
///
/// Bit 0 selects draft (high speed) printing per the Brother PT-P900 raster reference.
/// Bit 2 enables half-cut for printers with that feature (default true when this command isn't sent)
/// Bit 3 enables cut at the end of the print (default true when this command isn't sent)
/// Bit 4 enables special tape mode (all cuts are disable)
/// Bit 6 selects high-resolution mode
pub fn cmd_advanced_mode(
    quality: PrintQuality,
    special_tape: bool,
    cut_at_end: bool,
    half_cut: bool,
) -> Vec<u8> {
    let flags = ((quality == PrintQuality::HighRes) as u8) << 6
        | (special_tape as u8) << 4
        | (cut_at_end as u8) << 3
        | (half_cut as u8) << 2
        | ((quality == PrintQuality::Draft) as u8);
    vec![0x1B, 0x69, 0x4B, flags]
}

/// Construct the D460BT magic initialization command.
///
/// Sends ESC i d followed by 4 parameter bytes:
///   n1/n2: margin value as LE u16 (0x0001 = minimal margin)
///   n3: must be 0x4D or the print gets corrupted
///   n4: reserved (0x00)
pub fn cmd_d460bt_magic() -> Vec<u8> {
    vec![0x1B, 0x69, 0x64, 0x01, 0x00, 0x4D, 0x00]
}

/// Construct the D460BT chain print command.
///
/// Sends ESC i K 0x00 0x00.
/// The trailing 0x00 is a required NUL terminator.
pub fn cmd_d460bt_chain() -> Vec<u8> {
    vec![0x1B, 0x69, 0x4B, 0x00, 0x00]
}

/// Construct a raster data command without PackBits compression.
///
/// Format: G <length as 2 LE bytes> <data>
pub fn cmd_send_raster(data: &[u8]) -> Vec<u8> {
    let len = data.len() as u16;
    let mut buf = Vec::with_capacity(3 + data.len());
    buf.push(0x47); // G
    buf.push((len & 0xFF) as u8);
    buf.push((len >> 8) as u8);
    buf.extend_from_slice(data);
    buf
}

/// Construct a raster data command with PackBits "fake" compression.
///
/// The PackBits variant wraps the data with a header byte that indicates
/// the run length. For our purposes, we send uncompressed data with the
/// PackBits framing: G <total_len as 2 LE bytes> <(data.len()-1) as u8> <data>.
///
/// This is a "fake" PackBits encoding where the entire line is sent as a
/// single literal run.
pub fn cmd_send_raster_packbits(data: &[u8]) -> Vec<u8> {
    if data.is_empty() {
        return cmd_send_raster(data);
    }
    // PackBits literal run: control byte = (count - 1) for literal run
    let control_byte = (data.len() - 1) as u8;
    let total_len = (1 + data.len()) as u16;
    let mut buf = Vec::with_capacity(3 + 1 + data.len());
    buf.push(0x47); // G
    buf.push((total_len & 0xFF) as u8);
    buf.push((total_len >> 8) as u8);
    buf.push(control_byte);
    buf.extend_from_slice(data);
    buf
}

/// Construct the page flags / margin command.
///
/// Sends ESC i d followed by 2 bytes for the margin value (little-endian).
pub fn cmd_page_flags(margin: u16) -> Vec<u8> {
    vec![
        0x1B,
        0x69,
        0x64,
        (margin & 0xFF) as u8,
        ((margin >> 8) & 0xFF) as u8,
    ]
}

/// Create a blank raster line of the given width in pixels.
///
/// Returns a zeroed byte buffer of length `ceil(max_px / 8)`.
pub fn rasterline_blank(max_px: u16) -> Vec<u8> {
    vec![0u8; (max_px as usize).div_ceil(8)]
}

/// Options for building a print job command stream.
#[derive(Debug, Clone, Copy, Default)]
pub struct JobOptions {
    /// Media width in mm from the printer status (used by the info command).
    pub media_width: u8,
    /// Chain print: skip the final feed and cut.
    pub chain_print: bool,
    /// Request the precut command (only sent if the device supports it).
    pub precut: bool,
    /// Print quality (only acted on if the device supports it).
    pub quality: PrintQuality,
    /// This page is not the last one. It ends with a form feed (`0x0C`) so the
    /// printer can cut and accept the next label instead of holding one long
    /// strip in its expansion buffer.
    pub more_pages: bool,
    /// Leading feed in dots (`ESC i d`). `None` omits the command.
    pub margin_dots: Option<u16>,
    /// Send auto-cut (`ESC i M`) even when the model has no precut flag.
    ///
    /// Printers such as the PT-D600 otherwise feed the head-to-cutter distance,
    /// about 24 mm, in front of every cut label.
    pub force_precut: bool,
}

/// How much blank tape to feed before the raster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeadingFeed {
    /// The 2 mm minimum, except on models that already own `ESC i d`.
    #[default]
    Minimum,
    /// Exact `ESC i d` value. `None` omits the command.
    Dots(Option<u16>),
}

/// Minimum leading feed from the PT-H500/P700/E500 raster reference: 2 mm.
///
/// At 180 dpi that is 14 dots. At 360 dpi it is 28 dots. A smaller feed lets
/// the cutter clip the start of the first label.
pub fn minimum_feed_margin_dots(dpi: u16) -> u16 {
    let dots = (f64::from(dpi) * 2.0 / 25.4).round() as u16;
    dots.max(14)
}

/// Leading feed for a user-chosen separation.
///
/// Zero millimetres omits `ESC i d`. One millimetre is 7 dots at 180 dpi.
pub fn separation_margin_dots(mm: f64, dpi: u16) -> Option<u16> {
    if mm <= 0.0 || !mm.is_finite() || dpi == 0 {
        return None;
    }
    let dots = (mm * f64::from(dpi) / 25.4).round() as u16;
    Some(dots.max(1))
}

/// Build the complete command stream for one print job.
///
/// Returns the commands in send order, one chunk per USB transfer. Keeping
/// the chunks separate preserves the transfer timing of the original
/// per-command sends (a single huge transfer could stall on the printer's
/// internal buffer).
///
/// Sequence: rasterstart -> info -> d460bt_magic -> precut ->
/// d460bt_chain -> margin -> packbits -> raster lines -> finalize
///
/// The compression select (M) is the last control code before the raster
/// data, as specified by the Brother raster command references (e.g.
/// PT-P900 reference, section 2.2.3). Printers that boot in ESC/P mode
/// (PT-9700PC) lock up when M arrives before the raster mode switch.
pub fn build_print_job(lines: &[Vec<u8>], flags: DeviceFlags, opts: &JobOptions) -> Vec<Vec<u8>> {
    let use_packbits = flags.contains(DeviceFlags::RASTER_PACKBITS);
    let is_d460bt = flags.contains(DeviceFlags::D460BT_MAGIC);

    // Quality modes change the feed resolution along the tape. Keep the
    // physical length by duplicating lines (high resolution) or dropping
    // every other line (draft).
    let quality = if flags.contains(DeviceFlags::LEGACY_HIRES) {
        opts.quality
    } else {
        PrintQuality::Standard
    };
    let (repeat, step) = match quality {
        PrintQuality::Standard => (1, 1),
        PrintQuality::HighRes => (2, 1),
        PrintQuality::Draft => (1, 2),
    };
    let selected: Vec<&Vec<u8>> = lines.iter().step_by(step).collect();
    let line_count = (selected.len() * repeat) as u32;

    let mut job: Vec<Vec<u8>> = Vec::with_capacity(selected.len() * repeat + 8);

    job.push(cmd_raster_start(flags));

    // The standard quality path stays byte identical to the verified
    // stream; quality commands are only sent when a non-default mode is
    // requested on a device that supports it.
    if flags.contains(DeviceFlags::LEGACY_HIRES) && quality != PrintQuality::Standard {
        job.push(cmd_legacy_info(opts.media_width, quality));
        job.push(cmd_advanced_mode(quality, false, true, true));
    }

    if flags.contains(DeviceFlags::USE_INFO_CMD) {
        job.push(cmd_info(opts.media_width, line_count, flags));
    }

    if is_d460bt {
        job.push(cmd_d460bt_magic());
    }

    if opts.force_precut || (flags.contains(DeviceFlags::HAS_PRECUT) && opts.precut) {
        job.push(cmd_precut(true));
    }

    if is_d460bt && opts.chain_print {
        job.push(cmd_d460bt_chain());
    }

    // D460BT already uses ESC i d for its own init sequence.
    if let Some(margin) = opts.margin_dots.filter(|_| !is_d460bt) {
        job.push(cmd_page_flags(margin));
    }

    if use_packbits {
        job.push(cmd_enable_packbits());
    }

    for line in selected {
        for _ in 0..repeat {
            if rasterline_is_blank(line) {
                job.push(cmd_line_feed());
            } else if use_packbits {
                job.push(cmd_send_raster_packbits(line));
            } else {
                job.push(cmd_send_raster(line));
            }
        }
    }

    job.push(cmd_finalize(opts.chain_print || opts.more_pages, flags));

    job
}

/// Check if a raster line is entirely blank (all zeros).
pub fn rasterline_is_blank(line: &[u8]) -> bool {
    line.iter().all(|&b| b == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cmd_init() {
        let cmd = cmd_init();
        assert_eq!(cmd.len(), 102);
        assert!(cmd[..100].iter().all(|&b| b == 0));
        assert_eq!(cmd[100], 0x1B);
        assert_eq!(cmd[101], 0x40);
    }

    #[test]
    fn test_cmd_status_request() {
        assert_eq!(cmd_status_request(), vec![0x1B, 0x69, 0x53]);
    }

    #[test]
    fn test_cmd_auto_status_notification() {
        assert_eq!(
            cmd_auto_status_notification(true),
            vec![0x1B, 0x69, 0x21, 0x00]
        );
        assert_eq!(
            cmd_auto_status_notification(false),
            vec![0x1B, 0x69, 0x21, 0x01]
        );
    }

    #[test]
    fn test_cmd_raster_start_normal() {
        let cmd = cmd_raster_start(DeviceFlags::NONE);
        assert_eq!(cmd, vec![0x1B, 0x69, 0x52, 0x01]);
    }

    #[test]
    fn test_cmd_raster_start_p700() {
        let cmd = cmd_raster_start(DeviceFlags::P700_INIT);
        assert_eq!(cmd, vec![0x1B, 0x69, 0x61, 0x01]);
    }

    #[test]
    fn test_cmd_finalize_eject() {
        assert_eq!(cmd_finalize(false, DeviceFlags::NONE), vec![0x1A]);
    }

    #[test]
    fn test_cmd_finalize_chain() {
        assert_eq!(cmd_finalize(true, DeviceFlags::NONE), vec![0x0C]);
    }

    #[test]
    fn test_cmd_finalize_chain_d460bt() {
        // D460BT always uses eject
        assert_eq!(cmd_finalize(true, DeviceFlags::D460BT_MAGIC), vec![0x1A]);
    }

    #[test]
    fn test_cmd_precut() {
        assert_eq!(cmd_precut(true), vec![0x1B, 0x69, 0x4D, 0x40]);
        assert_eq!(cmd_precut(false), vec![0x1B, 0x69, 0x4D, 0x00]);
    }

    #[test]
    fn test_cmd_send_raster() {
        let data = vec![0xFF, 0x00, 0xAA];
        let cmd = cmd_send_raster(&data);
        assert_eq!(cmd[0], 0x47);
        assert_eq!(cmd[1], 0x03); // length low
        assert_eq!(cmd[2], 0x00); // length high
        assert_eq!(&cmd[3..], &data[..]);
    }

    #[test]
    fn test_cmd_send_raster_packbits() {
        let data = vec![0xFF, 0x00, 0xAA];
        let cmd = cmd_send_raster_packbits(&data);
        assert_eq!(cmd[0], 0x47);
        assert_eq!(cmd[1], 0x04); // total_len = 1 + 3 = 4
        assert_eq!(cmd[2], 0x00);
        assert_eq!(cmd[3], 0x02); // control byte = 3 - 1 = 2
        assert_eq!(&cmd[4..], &data[..]);
    }

    #[test]
    fn test_cmd_info() {
        let cmd = cmd_info(24, 100, DeviceFlags::NONE);
        assert_eq!(cmd.len(), 13);
        assert_eq!(cmd[0], 0x1B);
        assert_eq!(cmd[1], 0x69);
        assert_eq!(cmd[2], 0x7A);
        assert_eq!(cmd[3], 0x00); // n1: quality flags = 0
        assert_eq!(cmd[4], 0x00); // n2: media type = 0
        assert_eq!(cmd[5], 24); // n3: width
        assert_eq!(cmd[6], 0x00); // n4
        assert_eq!(cmd[7], 100); // n5: raster lines low byte
        assert_eq!(cmd[8], 0x00);
        assert_eq!(cmd[9], 0x00);
        assert_eq!(cmd[10], 0x00);
        assert_eq!(cmd[11], 0x00); // n9: not D460BT
        assert_eq!(cmd[12], 0x00); // n10
    }

    #[test]
    fn test_cmd_info_d460bt() {
        let cmd = cmd_info(24, 100, DeviceFlags::D460BT_MAGIC);
        assert_eq!(cmd[11], 0x02); // n9: D460BT feed control
    }

    #[test]
    fn test_cmd_d460bt_magic() {
        assert_eq!(
            cmd_d460bt_magic(),
            vec![0x1B, 0x69, 0x64, 0x01, 0x00, 0x4D, 0x00]
        );
    }

    #[test]
    fn test_cmd_d460bt_chain() {
        assert_eq!(cmd_d460bt_chain(), vec![0x1B, 0x69, 0x4B, 0x00, 0x00]);
    }

    #[test]
    fn test_cmd_page_flags() {
        let cmd = cmd_page_flags(0x0300);
        assert_eq!(cmd, vec![0x1B, 0x69, 0x64, 0x00, 0x03]);
    }

    // -- Whole-job byte stream tests --
    //
    // These pin the exact command sequence sent to the printer so protocol
    // changes are visible in review as byte-level diffs.

    fn flat(job: &[Vec<u8>]) -> Vec<u8> {
        job.concat()
    }

    #[test]
    fn test_job_plain_raster() {
        // Device without packbits (e.g. PT-2430PC): raw G lines only.
        let lines = vec![vec![0xFF, 0x00], vec![0x00, 0x00]];
        let opts = JobOptions {
            media_width: 12,
            chain_print: false,
            precut: false,
            quality: PrintQuality::Standard,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, DeviceFlags::NONE, &opts);
        let expected: Vec<u8> = [
            vec![0x1B, 0x69, 0x52, 0x01],       // ESC i R 01 raster start
            vec![0x47, 0x02, 0x00, 0xFF, 0x00], // G len data
            vec![0x5A],                         // Z blank line
            vec![0x1A],                         // print with feeding
        ]
        .concat();
        assert_eq!(flat(&job), expected);
    }

    #[test]
    fn test_job_packbits_p700() {
        // PT-P700 class: packbits framing plus ESC i a mode switch.
        let lines = vec![vec![0xAA, 0x55]];
        let flags = DeviceFlags::RASTER_PACKBITS
            .union(DeviceFlags::P700_INIT)
            .union(DeviceFlags::HAS_PRECUT);
        let opts = JobOptions {
            media_width: 24,
            chain_print: false,
            precut: true,
            quality: PrintQuality::Standard,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, flags, &opts);
        let expected: Vec<u8> = [
            vec![0x1B, 0x69, 0x61, 0x01],             // ESC i a 01 raster mode
            vec![0x1B, 0x69, 0x4D, 0x40],             // ESC i M precut on
            vec![0x4D, 0x02],                         // M 02, last before data
            vec![0x47, 0x03, 0x00, 0x01, 0xAA, 0x55], // G with packbits run
            vec![0x1A],
        ]
        .concat();
        assert_eq!(flat(&job), expected);
    }

    #[test]
    fn test_job_compression_select_is_last_control_code() {
        // Brother raster references place the compression select (M)
        // immediately before the raster data. Windows driver captures
        // (rasterprynt, PT-9800PCN) confirm this order. Printers that
        // boot in ESC/P mode lock up when M arrives earlier.
        let lines = vec![vec![0xFF]];
        let flags = DeviceFlags::RASTER_PACKBITS.union(DeviceFlags::HAS_PRECUT);
        let opts = JobOptions {
            media_width: 12,
            chain_print: false,
            precut: true,
            quality: PrintQuality::Standard,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, flags, &opts);
        let m_pos = job.iter().position(|c| c == &vec![0x4D, 0x02]).unwrap();
        assert_eq!(job[m_pos + 1][0], 0x47, "raster data must follow M");
    }

    #[test]
    fn test_job_chain_print() {
        let lines = vec![vec![0x01]];
        let opts = JobOptions {
            media_width: 12,
            chain_print: true,
            precut: false,
            quality: PrintQuality::Standard,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, DeviceFlags::NONE, &opts);
        assert_eq!(job.last().unwrap(), &vec![0x0C]); // form feed, no cut
    }

    #[test]
    fn test_job_precut_requires_device_support() {
        let lines = vec![vec![0x01]];
        let opts = JobOptions {
            media_width: 12,
            chain_print: false,
            precut: true,
            quality: PrintQuality::Standard,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, DeviceFlags::NONE, &opts);
        assert!(!flat(&job).windows(3).any(|w| w == [0x1B, 0x69, 0x4D]));
    }

    #[test]
    fn test_job_d460bt() {
        let lines = vec![vec![0x01]];
        let flags = DeviceFlags::P700_INIT
            .union(DeviceFlags::USE_INFO_CMD)
            .union(DeviceFlags::D460BT_MAGIC);
        let opts = JobOptions {
            media_width: 12,
            chain_print: true,
            precut: false,
            quality: PrintQuality::Standard,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, flags, &opts);
        let expected: Vec<u8> = [
            vec![0x1B, 0x69, 0x61, 0x01], // raster mode
            vec![
                0x1B, 0x69, 0x7A, 0x00, 0x00, 12, 0x00, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00,
            ], // ESC i z info
            vec![0x1B, 0x69, 0x64, 0x01, 0x00, 0x4D, 0x00], // D460BT magic
            vec![0x1B, 0x69, 0x4B, 0x00, 0x00], // D460BT chain
            vec![0x47, 0x01, 0x00, 0x01],
            vec![0x1A], // D460BT always ejects
        ]
        .concat();
        assert_eq!(flat(&job), expected);
    }

    /// Flags of the PT-9700PC as listed in the device table.
    fn pt9700_flags() -> DeviceFlags {
        DeviceFlags::RASTER_PACKBITS
            .union(DeviceFlags::P700_INIT)
            .union(DeviceFlags::HAS_PRECUT)
            .union(DeviceFlags::LEGACY_HIRES)
    }

    #[test]
    fn test_job_standard_quality_has_no_quality_commands() {
        // The hardware-verified standard path must stay byte identical:
        // no ESC i c and no ESC i K may appear.
        let lines = vec![vec![0xFF]];
        let opts = JobOptions {
            media_width: 24,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, pt9700_flags(), &opts);
        let bytes = flat(&job);
        assert!(!bytes.windows(3).any(|w| w == [0x1B, 0x69, 0x63]));
        assert!(!bytes.windows(3).any(|w| w == [0x1B, 0x69, 0x4B]));
    }

    #[test]
    fn test_job_hires_quality() {
        let lines = vec![vec![0xAA], vec![0x55]];
        let opts = JobOptions {
            media_width: 24,
            quality: PrintQuality::HighRes,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, pt9700_flags(), &opts);
        let expected: Vec<u8> = [
            vec![0x1B, 0x69, 0x61, 0x01],                       // raster mode
            vec![0x1B, 0x69, 0x63, 0x86, 0x09, 24, 0x00, 0x01], // ESC i c hires
            vec![0x1B, 0x69, 0x4B, 0x4c], // ESC i K hires bit with default half-cut and cut-at-end bits
            vec![0x4D, 0x02],             // packbits
            vec![0x47, 0x02, 0x00, 0x00, 0xAA], // line 1
            vec![0x47, 0x02, 0x00, 0x00, 0xAA], // line 1 repeated
            vec![0x47, 0x02, 0x00, 0x00, 0x55], // line 2
            vec![0x47, 0x02, 0x00, 0x00, 0x55], // line 2 repeated
            vec![0x1A],
        ]
        .concat();
        assert_eq!(flat(&job), expected);
    }

    #[test]
    fn test_job_draft_quality() {
        // Draft halves the feed resolution: every other line is dropped.
        let lines = vec![vec![0x01], vec![0x02], vec![0x03]];
        let opts = JobOptions {
            media_width: 12,
            quality: PrintQuality::Draft,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, pt9700_flags(), &opts);
        let expected: Vec<u8> = [
            vec![0x1B, 0x69, 0x61, 0x01],                       // raster mode
            vec![0x1B, 0x69, 0x63, 0x86, 0x09, 12, 0x00, 0x00], // ESC i c to require HG tape as draft mode needs it
            vec![0x1B, 0x69, 0x4B, 0x0d], // ESC i K draft bit with default half-cut and cut-at-end bits
            vec![0x4D, 0x02],             // packbits
            vec![0x47, 0x02, 0x00, 0x00, 0x01], // line 1
            vec![0x47, 0x02, 0x00, 0x00, 0x03], // line 3 (line 2 dropped)
            vec![0x1A],
        ]
        .concat();
        assert_eq!(flat(&job), expected);
    }

    #[test]
    fn test_job_quality_ignored_without_device_support() {
        let lines = vec![vec![0xFF]];
        let opts = JobOptions {
            media_width: 12,
            quality: PrintQuality::HighRes,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, DeviceFlags::RASTER_PACKBITS, &opts);
        let bytes = flat(&job);
        assert!(!bytes.windows(3).any(|w| w == [0x1B, 0x69, 0x63]));
        // Lines are not duplicated either.
        assert_eq!(bytes.iter().filter(|&&b| b == 0x47).count(), 1);
    }

    #[test]
    fn minimum_feed_margin_is_two_millimetres() {
        assert_eq!(minimum_feed_margin_dots(180), 14);
        assert_eq!(minimum_feed_margin_dots(360), 28);
    }

    #[test]
    fn one_millimetre_separation_sets_margin_and_auto_cut() {
        assert_eq!(separation_margin_dots(1.0, 180), Some(7));
        assert_eq!(separation_margin_dots(0.0, 180), None);
        let lines = vec![vec![0xAA]];
        let opts = JobOptions {
            margin_dots: Some(7),
            force_precut: true,
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, DeviceFlags::RASTER_PACKBITS, &opts);
        assert!(
            job.iter()
                .any(|chunk| chunk.as_slice() == [0x1B, 0x69, 0x64, 0x07, 0x00])
        );
        assert!(
            job.iter()
                .any(|chunk| chunk.as_slice() == [0x1B, 0x69, 0x4D, 0x40])
        );
    }

    #[test]
    fn margin_stays_ahead_of_raster_and_another_page_does_not_eject() {
        let lines = vec![vec![0xAA, 0x55]];
        let flags = DeviceFlags::RASTER_PACKBITS.union(DeviceFlags::HAS_PRECUT);
        let opts = JobOptions {
            media_width: 12,
            precut: true,
            more_pages: true,
            margin_dots: Some(14),
            ..JobOptions::default()
        };
        let job = build_print_job(&lines, flags, &opts);
        let margin_at = job
            .iter()
            .position(|chunk| chunk == &vec![0x1B, 0x69, 0x64, 0x0E, 0x00])
            .expect("margin command");
        let packbits_at = job
            .iter()
            .position(|chunk| chunk == &vec![0x4D, 0x02])
            .unwrap();
        assert!(margin_at < packbits_at);
        assert_eq!(job.last().unwrap(), &vec![0x0C]);
    }
}
