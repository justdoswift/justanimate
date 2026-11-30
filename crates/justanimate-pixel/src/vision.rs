//! macOS Vision 前景分割。
//!
//! 比按颜色抠底可靠得多：阴影、渐变背景、纯色底板都能一次去掉。
//! 非 macOS 或运行库缺失时返回 None，调用方回退到颜色抠图。

use image::RgbaImage;

/// 返回 (0/255 掩码, 识别到的实例数)。实例数是判断网格图的硬信号。
#[cfg(target_os = "macos")]
pub fn vision_mask(img: &RgbaImage) -> Option<(Vec<u8>, usize)> {
    use image::ImageFormat;
    use objc2::AnyThread;
    use objc2::runtime::AnyObject;
    use objc2_core_video::{
        CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
        CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
        CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    };
    use objc2_core_foundation::CFData;
    use objc2_foundation::NSDictionary;
    use objc2_image_io::CGImageSource;
    use objc2_vision::{
        VNGenerateForegroundInstanceMaskRequest, VNImageRequestHandler, VNImageOption, VNRequest,
    };
    use std::io::Cursor;

    // 与 Python 侧一致：按 RGB 编码，并且用 initWithCGImage 建 handler。
    // 用 initWithData 会让分割边缘差一个像素。
    let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut png = Vec::new();
    rgb.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).ok()?;

    let data = CFData::from_bytes(&png);
    let source = unsafe { CGImageSource::with_data(&data, None) }?;
    let cg = unsafe { source.image_at_index(0, None) }?;
    let options = NSDictionary::<VNImageOption, AnyObject>::new();
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(VNImageRequestHandler::alloc(), &cg, &options)
    };

    let request = unsafe {
        VNGenerateForegroundInstanceMaskRequest::init(VNGenerateForegroundInstanceMaskRequest::alloc())
    };
    let base: &VNRequest = &request;
    let requests = objc2_foundation::NSArray::from_slice(&[base]);
    handler.performRequests_error(&requests).ok()?;

    let observations = unsafe { request.results() }?;
    let obs = observations.iter().next()?;
    let instances = unsafe { obs.allInstances() };
    let buffer = unsafe {
        obs.generateScaledMaskForImageForInstances_fromRequestHandler_error(&instances, &handler)
    }
    .ok()?;

    let (pw, ph) = (CVPixelBufferGetWidth(&buffer), CVPixelBufferGetHeight(&buffer));
    let stride = CVPixelBufferGetBytesPerRow(&buffer);
    let format = CVPixelBufferGetPixelFormatType(&buffer);
    unsafe { CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) };
    let base = CVPixelBufferGetBaseAddress(&buffer);
    if base.is_null() {
        unsafe { CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) };
        return None;
    }

    let mut mask = vec![0u8; pw * ph];
    if format == 0x4C30_3066 {
        // OneComponent32Float
        let ptr = base as *const f32;
        for y in 0..ph {
            let row = unsafe { std::slice::from_raw_parts(ptr.add(y * stride / 4), pw) };
            for (x, v) in row.iter().enumerate() {
                mask[y * pw + x] = (v.clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
    } else {
        let ptr = base as *const u8;
        for y in 0..ph {
            let row = unsafe { std::slice::from_raw_parts(ptr.add(y * stride), pw) };
            mask[y * pw..y * pw + pw].copy_from_slice(row);
        }
    }
    unsafe { CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) };

    Some((mask, instances.count()))
}

#[cfg(not(target_os = "macos"))]
pub fn vision_mask(_img: &RgbaImage) -> Option<(Vec<u8>, usize)> {
    None
}
