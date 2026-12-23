//! Texterkennung mit dem in macOS eingebauten Vision-Framework. Läuft vollständig auf dem Gerät
//! und liest die Datei nur. Auf anderen Systemen steht sie nicht zur Verfügung.

pub const AVAILABLE: bool = cfg!(target_os = "macos");

#[cfg(not(target_os = "macos"))]
pub fn recognize(_: &std::path::Path) -> Option<String> {
    None
}

/// Ecken eines Blattes auf einem Foto: links oben, rechts oben, rechts unten, links unten, je x und y von 0 bis 1.
#[cfg(not(target_os = "macos"))]
pub fn corners(_: &std::path::Path) -> Option<[f64; 8]> {
    None
}

#[cfg(target_os = "macos")]
pub use mac::{corners, recognize};

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::AnyThread;
    use objc2_core_foundation::{CFURL, CGAffineTransform, CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
        CGPDFBox, CGPDFDocument, CGPDFPage};
    use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
    use objc2_vision::{VNDetectDocumentSegmentationRequest, VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel};
    use std::path::Path;

    /// Mehr Seiten kosten Minuten und bringen für die Suche wenig.
    const MAX_PAGES: usize = 40;
    /// Etwa 200 dpi bei A4, genug für kleine Schrift.
    const LONG_SIDE: f64 = 2300.0;

    pub fn recognize(path: &Path) -> Option<String> {
        let pdf = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
        if !pdf {
            return autoreleasepool(|_| {
                let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
                // SAFETY: gültige Datei-URL, leeres Optionsverzeichnis
                let handler = unsafe { VNImageRequestHandler::initWithURL_options(VNImageRequestHandler::alloc(), &url, &NSDictionary::new()) };
                read(&handler)
            });
        }
        let url = CFURL::from_file_path(path)?;
        let document = CGPDFDocument::with_url(Some(&url))?;
        if !CGPDFDocument::is_unlocked(Some(&document)) {
            return None;
        }
        let pages = CGPDFDocument::number_of_pages(Some(&document)).min(MAX_PAGES);
        let mut text = Vec::new();
        for number in 1..=pages {
            text.extend(autoreleasepool(|_| {
                let page = CGPDFDocument::page(Some(&document), number)?;
                let image = draw(&page)?;
                // SAFETY: gültiges Bild, leeres Optionsverzeichnis
                let handler = unsafe { VNImageRequestHandler::initWithCGImage_options(VNImageRequestHandler::alloc(), &image, &NSDictionary::new()) };
                read(&handler)
            }));
        }
        Some(text.join("\n\n"))
    }

    pub fn corners(path: &Path) -> Option<[f64; 8]> {
        autoreleasepool(|_| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
            // SAFETY: gültige Datei-URL, leeres Optionsverzeichnis
            let handler = unsafe { VNImageRequestHandler::initWithURL_options(VNImageRequestHandler::alloc(), &url, &NSDictionary::new()) };
            // SAFETY: Anfrage ohne eigene Einstellungen
            let request = unsafe { VNDetectDocumentSegmentationRequest::new() };
            let requests: Retained<NSArray<VNRequest>> = NSArray::from_slice(&[&***request]);
            handler.performRequests_error(&requests).ok()?;
            // SAFETY: nur Lesen der Ergebnisse nach dem Ende der Anfrage
            unsafe {
                let sheet = request.results()?.firstObject()?;
                if sheet.confidence() < 0.6 { return None; }
                // Vision zählt von unten, Bilder von oben.
                Some([sheet.topLeft(), sheet.topRight(), sheet.bottomRight(), sheet.bottomLeft()].map(|point| [point.x, 1.0 - point.y]).concat().try_into().ok()?)
            }
        })
    }

    /// Zeichnet eine Seite schwarz auf weiß in ein Bild im Arbeitsspeicher.
    fn draw(page: &CGPDFPage) -> Option<objc2_core_foundation::CFRetained<CGImage>> {
        let size = CGPDFPage::box_rect(Some(page), CGPDFBox::CropBox).size;
        let turned = CGPDFPage::rotation_angle(Some(page)).rem_euclid(180) == 90;
        let (width, height) = if turned { (size.height, size.width) } else { (size.width, size.height) };
        if width < 1.0 || height < 1.0 {
            return None;
        }
        let scale = LONG_SIDE / width.max(height);
        let (pixel_width, pixel_height) = ((width * scale).ceil(), (height * scale).ceil());
        let space = CGColorSpace::new_device_rgb();
        // SAFETY: Ohne eigenen Puffer verwaltet CoreGraphics den Speicher selbst.
        let context = unsafe { CGBitmapContextCreate(std::ptr::null_mut(), pixel_width as usize, pixel_height as usize, 8, 0, space.as_deref(), CGImageAlphaInfo::NoneSkipLast.0) }?;
        let context = Some(&*context);
        let zero = CGPoint { x: 0.0, y: 0.0 };
        CGContext::set_rgb_fill_color(context, 1.0, 1.0, 1.0, 1.0);
        CGContext::fill_rect(context, CGRect { origin: zero, size: CGSize { width: pixel_width, height: pixel_height } });
        CGContext::concat_ctm(context, CGAffineTransform { a: scale, b: 0.0, c: 0.0, d: scale, tx: 0.0, ty: 0.0 });
        let target = CGRect { origin: zero, size: CGSize { width, height } };
        CGContext::concat_ctm(context, CGPDFPage::drawing_transform(Some(page), CGPDFBox::CropBox, target, 0, true));
        CGContext::draw_pdf_page(context, Some(page));
        CGBitmapContextCreateImage(context)
    }

    fn read(handler: &VNImageRequestHandler) -> Option<String> {
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(true);
        request.setRecognitionLanguages(&NSArray::from_retained_slice(&[NSString::from_str("de-DE"), NSString::from_str("en-US")]));
        let requests: Retained<NSArray<VNRequest>> = NSArray::from_slice(&[&***request]);
        handler.performRequests_error(&requests).ok()?;
        let lines: Vec<String> = request.results()?.iter().filter_map(|line| line.topCandidates(1).firstObject()).map(|text| text.string().to_string()).collect();
        Some(lines.join("\n"))
    }
}
