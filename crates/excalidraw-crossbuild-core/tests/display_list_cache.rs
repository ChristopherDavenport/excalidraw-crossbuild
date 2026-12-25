//! The display list cache on a generated 2,000-element scene: a cached build
//! equals an uncached one, cold, warm, and after edits.

#[path = "support/scene_gen.rs"]
mod scene_gen;

use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::model::Element;
use excalidraw_crossbuild_core::mutate;
use excalidraw_crossbuild_core::render::display_list::{
    build_display_list, build_display_list_cached, DisplayListCache, DisplayListConfig,
};
use excalidraw_crossbuild_core::restore::{load_scene, RestoreOptions};
use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

#[test]
fn cached_build_matches_uncached_on_a_generated_scene() {
    let scene = scene_gen::generate_scene(2000, 7);
    let bytes = serde_json::to_vec(&scene).expect("scene serializes");
    let m = TestMeasurer::new();
    let mut env = DeterministicEnv::new(7);
    let mut elements: Vec<Element> =
        load_scene(&bytes, None, RestoreOptions::default(), &m, &mut env)
            .expect("generated scene restores")
            .elements;
    assert!(elements.len() > 1000);
    let config = DisplayListConfig::default();
    // Both sides start from the same env state, so embeddable labels match.
    let build = |elements: &[Element], cache: Option<&mut DisplayListCache>| {
        let mut env = DeterministicEnv::new(1);
        match cache {
            Some(cache) => {
                build_display_list_cached(elements, "#ffffff", &config, &m, &mut env, cache)
            }
            None => build_display_list(elements, "#ffffff", &config, &m, &mut env),
        }
    };

    let want = build(&elements, None);
    let mut cache = DisplayListCache::new();
    assert_eq!(build(&elements, Some(&mut cache)), want, "cold");
    let cold_len = cache.len();
    assert!(cold_len > 1000, "the cache holds the scene: {cold_len}");
    assert_eq!(build(&elements, Some(&mut cache)), want, "warm");
    assert_eq!(cache.len(), cold_len);

    // Edit about 20 elements spread over the scene.
    let step = elements.len() / 20;
    for i in (0..elements.len()).step_by(step).take(20) {
        mutate::mutate_element(&mut elements[i], &mut env, |e| e.x += 10.0);
    }
    let want = build(&elements, None);
    assert_eq!(build(&elements, Some(&mut cache)), want, "after edits");
    assert!(cache.len() <= elements.len());
}
