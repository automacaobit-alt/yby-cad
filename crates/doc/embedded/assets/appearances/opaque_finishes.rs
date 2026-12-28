//! Original illustrative opaque finishes; not measured optical or engineering data.
//! (name, sRGB color, metal fraction, perceptual roughness). IOR is an illustrative 1.5.
//! Separate names preserve the scalar library's appearance and saved assignments.
pub const OPAQUE_FINISHES: &[(&str, [u8; 3], f64, f64)] = &[
    ("Steel - Satin PBR", [158, 164, 172], 1.0, 0.4),
    ("Aluminum - Satin PBR", [204, 208, 214], 1.0, 0.3),
    ("Copper - Clean PBR", [204, 122, 80], 1.0, 0.25),
    ("ABS - Molded PBR", [222, 222, 216], 0.0, 0.4),
    ("PLA - Smooth PBR", [110, 160, 222], 0.0, 0.35),
    ("Wood - Oak Uniform PBR Preview", [190, 146, 92], 0.0, 0.65),
    ("Metal - Brushed Stainless Steel", [196, 199, 202], 1.0, 0.38),
    ("Metal - Brushed Aluminum", [208, 210, 213], 1.0, 0.34),
    ("Metal - Chrome", [222, 226, 230], 1.0, 0.06),
    ("Metal - Black Steel", [46, 47, 50], 1.0, 0.45),
    ("Metal - Rose Gold", [204, 142, 118], 1.0, 0.25),
    ("Glass - Mirror", [226, 231, 233], 1.0, 0.045),
    ("Plastic - Glossy White", [240, 240, 238], 0.0, 0.12),
    ("Plastic - Glossy Black", [22, 22, 24], 0.0, 0.12),
    ("Plastic - Matte Grey", [140, 142, 146], 0.0, 0.7),
    ("Paint - Matte White", [238, 237, 233], 0.0, 0.85),
    ("Paint - Matte Black", [32, 32, 34], 0.0, 0.85),
    ("Paint - Graphite", [74, 77, 82], 0.0, 0.75),
    ("Paint - Sand", [206, 190, 164], 0.0, 0.8),
    ("Paint - Sage Green", [138, 152, 128], 0.0, 0.8),
    ("Paint - Navy Blue", [36, 52, 82], 0.0, 0.8),
    ("Paint - Terracotta", [176, 98, 70], 0.0, 0.8),
];
