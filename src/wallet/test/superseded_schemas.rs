//! ERA fork: a wallet the previous base wrote, holding assets of schemas beta.9 superseded.
//!
//! rgb-schemas 0.11.2-rc.4 gives IFA and BFA new schema IDs. A contract keeps the ID it was issued
//! under for good, so an asset of the old ones (UTEXO's first signet USDT is a BFA) can no longer be
//! read as one, transferred or minted. The wallet around it has to go on.
//!
//! `fixtures/1f11096/` holds such a wallet, written by `era_fixtures::generate_schemas_fixture` at
//! `1f110965`, the tip of `era/next-bfa`.

use super::era_fixtures::*;
use super::scripted_chain::*;
use super::*;

struct OldWallet {
    chain: ScriptedChain,
    wallet: Wallet,
    online: Online,
    nia: String,
    ifa: String,
    bfa: String,
    _root: tempfile::TempDir,
}

fn old_wallet() -> OldWallet {
    let fixtures = fixture_dir("1f11096");
    let root = tempfile::tempdir().unwrap();
    let backup = root.path().join("schemas_file_backup.bin");
    fs::copy(fixtures.join("schemas_file_backup.bin"), &backup).unwrap();
    let data = root.path().join("data");
    restore_backup(
        backup.to_str().unwrap(),
        FIXTURE_PASSWORD,
        data.to_str().unwrap(),
    )
    .unwrap();
    let keys = restore_keys(
        BitcoinNetwork::Regtest,
        FIXTURE_MNEMONIC.to_string(),
        WitnessVersion::Taproot,
    )
    .unwrap();
    let mut wallet = Wallet::load(
        data.to_str().unwrap(),
        &keys.master_fingerprint,
        Some(FIXTURE_MNEMONIC.to_string()),
    )
    .unwrap();
    let chain =
        ScriptedChain::load(&fs::read_to_string(fixtures.join("schemas_chain.json")).unwrap());
    let online = wallet
        .go_online(OnlineOptions {
            complete_unrecorded_spends: true,
            ..online_options(&chain)
        })
        .unwrap();
    let assets = fs::read_to_string(fixtures.join("schemas_assets.txt")).unwrap();
    let [nia, ifa, bfa] = assets.lines().collect::<Vec<_>>()[..] else {
        panic!("three assets");
    };
    OldWallet {
        chain,
        wallet,
        online,
        nia: nia.to_string(),
        ifa: ifa.to_string(),
        bfa: bfa.to_string(),
        _root: root,
    }
}

fn balance(wallet: &Wallet, asset_id: &str) -> u64 {
    wallet
        .get_asset_balance(asset_id.to_string())
        .unwrap()
        .settled
}

// the wallet opens, lists every asset it held with its balance, and its other assets go on; the
// superseded schemas stay in the stock next to the ones that replace them
#[test]
#[parallel]
fn a_wallet_holding_assets_of_superseded_schemas_goes_on() {
    let old = old_wallet();
    let assets = old.wallet.list_assets(vec![]).unwrap();
    assert_eq!(assets.nia.unwrap()[0].asset_id, old.nia);
    assert_eq!(assets.ifa.unwrap()[0].asset_id, old.ifa);
    assert_eq!(assets.bfa.unwrap()[0].asset_id, old.bfa);
    assert_eq!(balance(&old.wallet, &old.nia), AMOUNT);
    assert_eq!(balance(&old.wallet, &old.ifa), AMOUNT);
    assert_eq!(balance(&old.wallet, &old.bfa), 0);
    for (asset_id, asset_schema) in [(&old.ifa, AssetSchema::Ifa), (&old.bfa, AssetSchema::Bfa)] {
        let metadata = old.wallet.get_asset_metadata(asset_id.clone()).unwrap();
        assert_eq!(metadata.asset_schema, asset_schema);
        let txn = old.wallet.database().begin_transaction().unwrap();
        let stock = old.wallet.rgb_stock(&txn).unwrap();
        let contract = stock
            .genesis(ContractId::from_str(asset_id).unwrap())
            .unwrap();
        let known: HashSet<_> = stock.schemata().unwrap().iter().map(|s| s.id).collect();
        assert_ne!(contract.schema_id, SchemaId::from(asset_schema));
        assert!(known.contains(&contract.schema_id));
        assert!(known.contains(&SchemaId::from(asset_schema)));
    }

    // another asset of it is sent
    let mut party = Issuer {
        wallet: old.wallet,
        online: old.online,
        asset_id: old.nia,
    };
    let (begin, signed, _) = begin_send(&old.chain, &mut party, AMOUNT_SMALL, true);
    party.wallet.send_end(party.online, signed).unwrap();
    old.chain.mine(1);
    party
        .wallet
        .refresh(party.online, None, vec![], false)
        .unwrap();
    assert_eq!(
        status_of(&party.wallet, begin.batch_transfer_idx.unwrap()),
        TransferStatus::Settled
    );
    assert_eq!(
        spendable(&party.wallet, &party.asset_id),
        AMOUNT - AMOUNT_SMALL
    );
    assert_eq!(balance(&party.wallet, &old.ifa), AMOUNT);
}

// the previous base knew five schemas, as many as beta.9 does: upstream's setup counts them, and
// would never give this wallet the new IFA and BFA (Error::UnknownRgbSchema or a missing schema at
// the first contract of one)
#[test]
#[parallel]
fn a_wallet_that_knew_every_schema_gets_the_ones_that_replace_them() {
    let old = old_wallet();
    let new = old
        .wallet
        .issue_asset_ifa(
            Some(TICKER.to_string()),
            NAME.to_string(),
            PRECISION,
            vec![AMOUNT],
            vec![],
            None,
            false,
            None,
            true,
        )
        .unwrap()
        .asset_id;
    assert_eq!(balance(&old.wallet, &new), AMOUNT);
    assert_eq!(balance(&old.wallet, &old.ifa), AMOUNT);
}
