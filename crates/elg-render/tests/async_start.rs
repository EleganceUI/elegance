//! A context made by awaiting it, as a page must, is the same as one made by waiting for it.

use elg_render::gpu::{GpuContext, GpuOptions};

#[test]
fn a_context_made_by_awaiting_it_is_a_device_that_is_not_lost() {
    let made = pollster::block_on(GpuContext::new_async(GpuOptions::from_env()));

    let context = match made {
        Ok(context) => context,
        Err(error) => {
            assert!(
                std::env::var("ELG_GPU_REQUIRED").is_err(),
                "no adapter, and ELG_GPU_REQUIRED is set: {error}"
            );
            eprintln!("skipping: {error}");

            return;
        }
    };

    assert!(!context.errors().device_lost());
    assert_eq!(context.generation(), 0);
    assert!(!context.info().name.is_empty());
}
