#![cfg(not(debug_assertions))] // Tests run too slow in debug.

//! Fulu → Bib (EIP-8142 "block-in-blobs") fork transition.

use beacon_chain::test_utils::BeaconChainHarness;
use types::*;

const VALIDATOR_COUNT: usize = 32;
type E = MainnetEthSpec;

/// Produce blocks through the Fulu → Bib boundary against the mock execution
/// layer, exercising the `engine_getPayloadV7` / `engine_newPayloadV6` round
/// trip and the `upgrade_to_bib` state upgrade.
#[tokio::test]
async fn fulu_to_bib_transition() {
    let bib_fork_epoch = Epoch::new(2);
    let bib_fork_slot = bib_fork_epoch.start_slot(E::slots_per_epoch());

    let mut spec = ForkName::Fulu.make_genesis_spec(E::default_spec());
    spec.bib_fork_epoch = Some(bib_fork_epoch);

    let harness = BeaconChainHarness::builder(E::default())
        .spec(spec.into())
        .deterministic_keypairs(VALIDATOR_COUNT)
        .fresh_ephemeral_store()
        .mock_execution_layer()
        .build();

    // Always include at least one blob transaction per payload, so the
    // versioned-hashes check runs with a non-empty type-3 suffix under Bib.
    harness.execution_block_generator().set_min_blob_count(1);

    /*
     * Genesis and the epochs up to the fork are Fulu.
     */
    assert!(harness.chain.head_snapshot().beacon_block.as_fulu().is_ok());

    Box::pin(harness.extend_to_slot(bib_fork_slot - 1)).await;

    let pre_fork_head = harness.chain.head_snapshot();
    assert_eq!(pre_fork_head.beacon_block.slot(), bib_fork_slot - 1);
    assert!(pre_fork_head.beacon_block.as_fulu().is_ok());

    /*
     * Cross the fork boundary: the state upgrades and block production
     * switches to the Bib block/payload variants.
     */
    Box::pin(harness.extend_slots(1)).await;

    let head = harness.chain.head_snapshot();
    assert_eq!(head.beacon_block.slot(), bib_fork_slot);
    let bib_block = head
        .beacon_block
        .as_bib()
        .expect("head block at the fork slot is a Bib block");

    // The mock EL serves Bib payloads with no payload blobs: an empty access
    // list and a zero leading-blob count, but a real (non-default) payload.
    let payload = &bib_block.message.body.execution_payload.execution_payload;
    assert_eq!(payload.payload_blob_count, 0);
    assert_ne!(payload.block_hash, ExecutionBlockHash::zero());

    // The state was upgraded by `upgrade_to_bib` with the right fork versions.
    let state = harness.get_current_state();
    assert!(matches!(state, BeaconState::Bib(_)));
    assert_eq!(
        state.fork().previous_version,
        harness.spec.fulu_fork_version
    );
    assert_eq!(state.fork().current_version, harness.spec.bib_fork_version);

    /*
     * The chain keeps producing and importing Bib blocks past the boundary.
     */
    Box::pin(harness.extend_slots(2)).await;

    let head = harness.chain.head_snapshot();
    assert_eq!(head.beacon_block.slot(), bib_fork_slot + 2);
    let next_payload = &head
        .beacon_block
        .as_bib()
        .expect("post-fork head is still a Bib block")
        .message
        .body
        .execution_payload
        .execution_payload;
    assert_eq!(
        next_payload.block_number,
        payload.block_number + 2,
        "execution chain advances under Bib"
    );
}
