//! Errors.
//!
//! This module defines the [`Error`] enum, containing all error variants returned by functions in
//! the library.

use super::*;

/// The error variants returned by functions.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Deserialize, Serialize)]
pub enum Error {
    /// No need to create more allocations
    #[error("Allocations already available")]
    AllocationsAlreadyAvailable,

    /// The asset is already known to the wallet
    #[error("Asset with id {asset_id} is already known")]
    AssetAlreadyKnown {
        /// Asset ID
        asset_id: String,
    },

    /// The consignment is not for the expected asset
    #[error("Consignment is for asset {actual} instead of the expected {expected}")]
    AssetIdMismatch {
        /// The expected asset ID
        expected: String,
        /// The asset ID of the consignment
        actual: String,
    },

    /// Requested asset was not found
    #[error("Asset with id {asset_id} not found")]
    AssetNotFound {
        /// Asset ID
        asset_id: String,
    },

    /// The requested batch transfer was not found
    #[error("Batch transfer with idx {idx} not found")]
    BatchTransferNotFound {
        /// Transfer idx
        idx: i32,
    },

    /// The wallet has already been loaded on a different bitcoin network
    #[error("Bitcoin network mismatch")]
    BitcoinNetworkMismatch,

    /// Requested pending vanilla TX cannot be aborted
    #[error("Pending vanilla TX cannot be aborted")]
    CannotAbortPendingVanillaTx,

    /// A wallet cannot go online twice with different data
    #[error("Cannot change online object")]
    CannotChangeOnline,

    /// The given PSBTs cannot be combined
    #[error("The given PSBTs cannot be combined")]
    CannotCombinePsbts,

    /// Requested batch transfer cannot be deleted
    #[error("Batch transfer cannot be deleted")]
    CannotDeleteBatchTransfer,

    /// The transfer has already failed or progressed, so it cannot be ended again
    #[error("Transfer cannot be ended: {txid}")]
    CannotEndTransfer {
        /// Transfer TXID
        txid: String,
    },

    /// Cannot estimate fees
    #[error("Cannot estimate fees")]
    CannotEstimateFees,

    /// Requested batch transfer cannot be failed
    #[error("Batch transfer cannot be set to failed status")]
    CannotFailBatchTransfer,

    /// The given PSBT cannot be finalized
    #[error("The given PSBT cannot be finalized")]
    CannotFinalizePsbt,

    /// An asset cannot be linked to itself
    #[error("An asset cannot be linked to itself")]
    CannotLinkToItself,

    /// An out-of-band ACK cannot be provided for this transfer
    #[error("Cannot provide out-of-band ACK: {details}")]
    CannotProvideOutOfBandAck {
        /// Error details
        details: String,
    },

    /// An out-of-band consignment cannot be provided for this transfer
    #[error("Cannot provide out-of-band consignment: {details}")]
    CannotProvideOutOfBandConsignment {
        /// Error details
        details: String,
    },

    /// The address passed to a witness receive cannot be reused
    #[error("Cannot reuse address: {details}")]
    CannotReuseAddress {
        /// Error details
        details: String,
    },

    /// The schema cannot be used on mainnet, unless the wallet opts into it by setting
    /// `allow_reckless_schemas` (see `WalletData`)
    #[error("Cannot use {asset_schema} schema on mainnet")]
    CannotUseSchemaOnMainnet {
        /// Asset schema
        asset_schema: AssetSchema,
    },

    /// The consignment has opouts rejected by the reject list of its asset, among the inputs and
    /// outputs of its terminal operations (see `validate_consignment`) or, for a wallet accepting
    /// a transfer, among the assignments it receives (see `accept_transfer_consignment`)
    #[error("Consignment rejected by the reject list, rejected opouts: {opouts:?}")]
    ConsignmentRejected {
        /// The rejected opouts
        opouts: Vec<String>,
    },

    /// The consignment failed validation
    #[error("Consignment validation failed: {details}")]
    ConsignmentValidationFailed {
        /// Error details
        details: String,
    },

    /// A database error has been encountered
    #[error("Database error: {details}")]
    Database {
        /// Error details
        details: String,
    },

    /// Two proxy authentication key entries resolve to the same proxy URL
    #[error("Duplicate proxy authentication key: {details}")]
    DuplicateProxyAuthKey {
        /// Error details
        details: String,
    },

    /// The provided file is empty
    #[error("Empty file: {file_path}")]
    EmptyFile {
        /// File path
        file_path: String,
    },

    /// An EVM RPC endpoint being configured (see
    #[cfg_attr(
        feature = "_online",
        doc = "[`OnlineOptions::evm_chains`](crate::wallet::OnlineOptions::evm_chains))"
    )]
    #[cfg_attr(not(feature = "_online"), doc = "`OnlineOptions::evm_chains`)")]
    /// is connected to a chain other than the one it is configured for
    #[error(
        "EVM chain ID mismatch: the bridge lives on chain ID {expected}, the RPC endpoint is on \
         chain ID {actual}"
    )]
    EvmChainIdMismatch {
        /// Chain ID of the bridge contract, as committed in the asset's genesis
        expected: u64,
        /// Chain ID reported by the configured EVM RPC endpoint
        actual: u64,
    },

    /// The provided expiration is invalid (in the past or too far in the future)
    #[error("Invalid expiration")]
    ExpirationInvalid,

    /// Syncing BDK with the blockchain has failed
    #[error("Failed bdk sync: {details}")]
    FailedBdkSync {
        /// Error details
        details: String,
    },

    /// Broadcasting the PSBT has failed
    #[error("Failed broadcast: {details}")]
    FailedBroadcast {
        /// Error details
        details: String,
    },

    /// Issued RGB asset has failed the validity check
    #[error("Failed issuance. Register status: {details}")]
    FailedIssuance {
        /// Error details
        details: String,
    },

    /// The file already exists
    #[error("The file already exists: {path}")]
    FileAlreadyExists {
        /// The file path
        path: String,
    },

    /// The file is larger than the max size allowed
    #[error("The file {file_path} is larger than the max allowed size of {max_size} bytes")]
    FileTooLarge {
        /// The file path
        file_path: String,
        /// The max size allowed, in bytes
        max_size: u64,
    },

    /// The master fingerprint derived from the mnemonic doesn't match the provided one
    #[error("Fingerprint mismatch")]
    FingerprintMismatch,

    /// ERA fork: the forwarder of `OnlineOptions::forwarder_url` refused to carry a request
    /// (status 403 with an `X-Era-Forward-Refused` header and an `X-Era-Forward-Session` header
    /// naming the path of the forwarder's URL).
    ///
    /// This is the forwarder's policy speaking, not the target: the same request gets the same
    /// answer until something changes on the forwarder's side (its allowlist, a user's consent).
    #[error("Forwarder refused the request for {target}: {reason}")]
    ForwarderRefused {
        /// The URL the request was meant for, as sent in `X-Era-Forward-Target`
        target: String,
        /// The value of the forwarder's `X-Era-Forward-Refused` header
        reason: String,
    },

    /// A proxy payload, decrypted if it was encrypted, doesn't match its expected hash
    #[error("Hash mismatch")]
    HashMismatch,

    /// An I/O error has been encountered
    #[error("I/O error: {details}")]
    IO {
        /// Error details
        details: String,
    },

    /// An inconsistency has been detected between the wallet's internal (database) and external
    /// (BDK, RGB) data
    #[error("Data is inconsistent ({details}). Please check its integrity.")]
    Inconsistency {
        /// Error details
        details: String,
    },

    /// An error was received from the indexer
    #[error("Indexer error: {details}")]
    Indexer {
        /// Error details
        details: String,
    },

    /// The provided directory does not exist
    #[error("Inexistent data directory")]
    InexistentDataDir,

    /// The wallet directory holds no manifest to load the wallet from
    #[error("Inexistent wallet manifest: {path}")]
    InexistentWalletManifest {
        /// The manifest path
        path: String,
    },

    /// There are not enough available allocation slots (UTXOs with available slots)
    #[error("Insufficient allocations")]
    InsufficientAllocationSlots,

    /// There are not enough assignments of the requested asset to fulfill the request
    #[cfg(feature = "_online")]
    #[error("Insufficient total assignments for asset: {asset_id}")]
    InsufficientAssignments {
        /// Asset ID
        asset_id: String,
        /// Available assignments
        available: AssignmentsCollection,
    },

    /// There are not enough bitcoins to fulfill the request
    #[error("Insufficient bitcoin funds: needed '{needed}', available '{available}'")]
    InsufficientBitcoins {
        /// Sats needed for some transaction
        needed: u64,
        /// Sats available for spending
        available: u64,
    },

    /// An internal error has been encountered
    #[error("Internal error: {details}")]
    Internal {
        /// Error details
        details: String,
    },

    /// An invalid bitcoin address has been provided
    #[error("Address error: {details}")]
    InvalidAddress {
        /// Error details
        details: String,
    },

    /// An invalid 0 amount has been provided
    #[error("Amount 0 is invalid")]
    InvalidAmountZero,

    /// An invalid assignment has been provided
    #[error("Invalid assignment")]
    InvalidAssignment,

    /// The provided attachments are invalid
    #[error("Invalid attachments: {details}")]
    InvalidAttachments {
        /// Error details
        details: String,
    },

    /// The provided external chain block, before which the lock of a mint has to be included,
    /// leaves no block for it
    #[error("Invalid before block: {details}")]
    InvalidBeforeBlock {
        /// Error details
        details: String,
    },

    /// Keys derived from the provided data do not match
    #[error("Invalid bitcoin keys")]
    InvalidBitcoinKeys,

    /// Invalid bitcoin network
    #[error("Invalid bitcoin network: {network}")]
    InvalidBitcoinNetwork {
        /// The invalid network
        network: String,
    },

    /// The provided burn reason is invalid
    #[error("Invalid burn reason: {details}")]
    InvalidBurnReason {
        /// Error details
        details: String,
    },

    /// The provided coloring info is invalid
    #[error("Invalid coloring info")]
    InvalidColoringInfo {
        /// Error details
        details: String,
    },

    /// The consignment is invalid
    #[error("Invalid consignment")]
    InvalidConsignment,

    /// The content signature was rejected as invalid
    #[error("Invalid content signature")]
    InvalidContentSignature,

    /// The provided file is not a contract consignment
    #[error("Invalid contract: {file_path}")]
    InvalidContract {
        /// File path
        file_path: String,
    },

    /// The provided contract ID is invalid
    #[error("Invalid contract ID: {contract_id}")]
    InvalidContractId {
        /// The invalid contract ID
        contract_id: String,
    },

    /// The provided cosigner is invalid
    #[error("Invalid cosigner: {details}")]
    InvalidCosigner {
        /// Error details
        details: String,
    },

    /// The provided asset details is invalid
    #[error("Invalid details: {details}")]
    InvalidDetails {
        /// Error details
        details: String,
    },

    /// Electrum server does not provide the required functionality
    ///
    /// There are multiple electrum server variants and one with `verbose` support in
    /// `blockchain.transaction.get` is required, see this
    /// [issue](https://github.com/Blockstream/electrs/pull/36) on blockstream's electrs fork for
    /// more info
    #[error("Invalid electrum server: {details}")]
    InvalidElectrum {
        /// Error details
        details: String,
    },

    /// A proxy payload is malformed or cannot be decrypted
    #[error("Invalid encrypted blob: {details}")]
    InvalidEncryptedBlob {
        /// Error details
        details: String,
    },

    /// The endpoint signature was rejected as invalid
    #[error("Invalid endpoint auth signature")]
    InvalidEndpointAuthSignature,

    /// Trying to request fee estimation for an invalid block number, it must be between 1 and 1008
    #[error("Trying to request fee estimation for an invalid block number")]
    InvalidEstimationBlocks,

    /// The provided EVM chain configuration is invalid (see
    #[cfg_attr(
        feature = "_online",
        doc = "[`OnlineOptions::evm_chains`](crate::wallet::OnlineOptions::evm_chains))"
    )]
    #[cfg_attr(not(feature = "_online"), doc = "`OnlineOptions::evm_chains`)")]
    #[error("Invalid EVM chain: {details}")]
    InvalidEvmChain {
        /// Error details
        details: String,
    },

    /// The provided EVM contract address is invalid
    #[error("Invalid EVM contract address: {details}")]
    InvalidEvmContractAddress {
        /// Error details
        details: String,
    },

    /// The provided EVM RPC URL is invalid, the endpoint cannot be reached or it doesn't serve
    /// what confirming mint locks needs (the latest finalized block and the contract state as of
    /// it)
    #[error("Invalid EVM RPC URL: {details}")]
    InvalidEvmRpcUrl {
        /// Error details
        details: String,
    },

    /// The provided expiration is invalid
    #[error("Invalid expiration")]
    InvalidExpiration,

    /// The provided fee rate is invalid
    #[error("Invalid fee rate: {details}")]
    InvalidFeeRate {
        /// Error details
        details: String,
    },

    /// The provided file path is invalid
    #[error("Invalid file path: {file_path}")]
    InvalidFilePath {
        /// File path
        file_path: String,
    },

    /// The fingerprint is invalid
    #[error("Invalid fingerprint")]
    InvalidFingerprint,

    /// The provided indexer is invalid
    #[error("Invalid indexer: {details}")]
    InvalidIndexer {
        /// Error details
        details: String,
    },

    /// The provided invoice is invalid
    #[error("Invalid invoice: {details}")]
    InvalidInvoice {
        /// Error details
        details: String,
    },

    /// The requested keychain layout (coin types and keychain indexes) is invalid
    #[error("Invalid keychain layout: {details}")]
    InvalidKeychainLayout {
        /// Error details
        details: String,
    },

    /// The contract that is linked from or to cannot be linked
    #[error("Contract {contract_id} cannot be linked: {details}")]
    InvalidLinkedContract {
        /// The contract ID
        contract_id: String,
        /// Error details
        details: String,
    },

    /// The provided mnemonic phrase is invalid
    #[error("Invalid mnemonic error: {details}")]
    InvalidMnemonic {
        /// Error details
        details: String,
    },

    /// Invalid multisig threshold
    #[error("Invalid multisig threshold: required={required} with total={total}")]
    InvalidMultisigThreshold {
        /// Required threshold
        required: u8,
        /// Total cosigners
        total: u8,
    },

    /// The provided asset name is invalid
    #[error("Invalid name: {details}")]
    InvalidName {
        /// Error details
        details: String,
    },

    /// The provided asset precision is invalid
    #[error("Invalid precision: {details}")]
    InvalidPrecision {
        /// Error details
        details: String,
    },

    /// The provided proxy authentication key is invalid
    #[error("Invalid proxy authentication key: {details}")]
    InvalidProxyAuthKey {
        /// Error details
        details: String,
    },

    /// The proxy auth signature was rejected as invalid
    #[error("Invalid proxy auth signature")]
    InvalidProxyAuthSignature,

    /// The provided proxy URL points to a proxy running an unsupported protocol version
    #[error("Invalid proxy protocol version: {version}")]
    InvalidProxyProtocol {
        /// Detected version
        version: String,
    },

    /// The provided PSBT is invalid
    #[error("Invalid PSBT: {details}")]
    InvalidPsbt {
        /// Error details
        details: String,
    },

    /// The provided pubkey is invalid
    #[error("Invalid pubkey: {details}")]
    InvalidPubkey {
        /// Error details
        details: String,
    },

    /// The provided invoice quota is invalid
    #[error("Invalid quota: {details}")]
    InvalidQuota {
        /// Error details
        details: String,
    },

    /// The provided recipient data is invalid
    #[error("The provided recipient data is invalid: {details}")]
    InvalidRecipientData {
        /// Error details
        details: String,
    },

    /// The provided recipient ID is neither a blinded UTXO or a script
    #[error("The provided recipient ID is neither a blinded UTXO or a script")]
    InvalidRecipientID,

    /// The provided recipient map is invalid
    #[error("The provided recipient map is invalid")]
    InvalidRecipientMap,

    /// The provided recipient ID is for a different network than the wallet's one
    #[error("The provided recipient ID is for a different network than the wallet's one")]
    InvalidRecipientNetwork,

    /// The reject list resolver returned an invalid reject list (see
    /// [`ResolveRejectList`](crate::no_wallet::ResolveRejectList))
    #[error("Invalid reject list: {details}")]
    InvalidRejectList {
        /// Error details
        details: String,
    },

    /// The provided reject list URL is invalid
    #[error("Invalid reject list URL: {details}")]
    InvalidRejectListUrl {
        /// Error details
        details: String,
    },

    /// The provided asset ticker is invalid
    #[error("Invalid ticker: {details}")]
    InvalidTicker {
        /// Error details
        details: String,
    },

    /// The provided transport endpoint is invalid
    #[error("Invalid transport endpoint: {details}")]
    InvalidTransportEndpoint {
        /// Error details
        details: String,
    },

    /// The provided transport endpoints are invalid
    #[error("Invalid transport endpoints: {details}")]
    InvalidTransportEndpoints {
        /// Error details
        details: String,
    },

    /// The provided TXID is invalid
    #[error("Invalid TXID")]
    InvalidTxid,

    /// The provided vanilla keychain is invalid
    #[error("Invalid vanilla keychain")]
    InvalidVanillaKeychain,

    /// The provided forwarder URL is invalid (it must be plain http to a loopback IP literal, with
    /// a path)
    #[error("Invalid forwarder URL: {details}")]
    InvalidForwarderUrl {
        /// Error details
        details: String,
    },

    /// ERA fork: a URL a request would be forwarded for (a transport endpoint, a reject-list URL)
    /// carries userinfo or a fragment, so it is not sent to the forwarder of
    /// `OnlineOptions::forwarder_url` at all.
    ///
    /// Such a URL comes from a counterparty's invoice or an asset contract, and userinfo can put
    /// a trusted-looking name before the real host (`https://known.host@other.host/`). No request
    /// is made.
    #[error("Invalid forward target: {details}")]
    InvalidForwardTarget {
        /// Error details
        details: String,
    },

    /// Invalid witness version
    #[error("Invalid witness version: {witness_version}")]
    InvalidWitnessVersion {
        /// The invalid witness version
        witness_version: String,
    },

    /// The recipient proxy refused the transfer as the invoice has expired, or the invoice
    /// expiration has passed before the transfer could be created (or, for a mint, is too close
    /// to leave time for the lock)
    #[error("Invoice expired")]
    InvoiceExpired,

    /// The invoice has not been reserved on the recipient proxy
    #[error("Invoice not reserved")]
    InvoiceNotReserved,

    /// The invoice cannot accept more transfers on the recipient proxy
    #[error("Invoice quota exceeded")]
    InvoiceQuotaExceeded,

    /// A mint cannot spend the last mint right of the wallet, which would be left unable to mint
    #[error("Cannot mint with the last mint right")]
    LastMintRight,

    /// The maximum fee has been exceeded
    #[error("Max fee exceeded for transfer with TXID: {txid}")]
    MaxFeeExceeded {
        /// TXID of the transfer having fee issues
        txid: String,
    },

    /// The minimum fee is not met
    #[error("Min fee not met for transfer with TXID: {txid}")]
    MinFeeNotMet {
        /// TXID of the transfer having fee issues
        txid: String,
    },

    /// The lock of the mint operation was not included on the external chain before the block the
    /// mint commits to, and never will be: the mint will never be confirmed
    #[error("Lock for mint operation {opid} not included before block {before_block}")]
    MintLockExpired {
        /// ID of the mint operation
        opid: String,
        /// External chain block the lock had to be included before
        before_block: u64,
    },

    /// No confirmed mint lock committing to the mint operation and to the TX including it (see
    #[cfg_attr(
        feature = "_online",
        doc = "[`ReceivedMint::lock_id`](crate::wallet::ReceivedMint::lock_id))"
    )]
    #[cfg_attr(not(feature = "_online"), doc = "`ReceivedMint::lock_id`)")]
    /// was found on the external chain (yet): it may still be, e.g. once the lock is made or
    /// finalized
    #[error("Lock for mint operation {opid} not found on the external chain")]
    MintLockNotFound {
        /// ID of the mint operation
        opid: String,
    },

    /// Cannot mark operation as processed
    #[error("Cannot mark operation as processed: {details}")]
    MultisigCannotMarkOperationProcessed {
        /// Error details
        details: String,
    },

    /// Cannot respond to operation
    #[error("Cannot respond to operation: {details}")]
    MultisigCannotRespondToOperation {
        /// Error details
        details: String,
    },

    /// Multisig hub service error
    #[error("Multisig hub service error: {details}")]
    MultisigHubService {
        /// Error details
        details: String,
    },

    /// The operation was created with the previous proxy protocol and cannot be processed; the
    /// hub sync does not move past it, as the group must be drained with the previous version
    #[error(
        "Operation with idx {operation_idx} was created with the previous proxy protocol, the group must be drained with the previous version"
    )]
    MultisigLegacyOperation {
        /// Operation idx
        operation_idx: i32,
    },

    /// Cannot initiate a new operation while another is in progress
    #[error("Cannot initiate a new operation while another is in progress")]
    MultisigOperationInProgress,

    /// The requested operation was not found
    #[error("Operation with idx {operation_idx} not found")]
    MultisigOperationNotFound {
        /// Operation idx
        operation_idx: i32,
    },

    /// Transfer status already set to a different value
    #[error("Transfer status already set to a different value")]
    MultisigTransferStatusMismatch,

    /// Received unexpected data from hub
    #[error("Unexpected hub data: {details}")]
    MultisigUnexpectedData {
        /// Error details
        details: String,
    },

    /// The user is not a cosigner
    #[error("User is not a cosigner")]
    MultisigUserNotCosigner,

    /// A network error occurred
    #[error("Network error: {details}")]
    Network {
        /// Error details
        details: String,
    },

    /// The consignment has claims (mint locks) to confirm, but no claim resolver was
    /// provided (see
    /// [`validate_consignment_with_resolver`](crate::no_wallet::validate_consignment_with_resolver))
    #[error("No claim resolver provided to confirm the consignment's claims")]
    NoClaimResolver,

    /// Cannot burn an asset with zero amount
    #[error("Burn request with zero amount")]
    NoBurnAmount,

    /// No consignment found
    #[error("No consignment found")]
    NoConsignment,

    /// No cosigners supplied
    #[error("No cosigners supplied")]
    NoCosignersSupplied,

    /// No EVM RPC URL is configured for the chain the asset's bridge lives on (see
    #[cfg_attr(
        feature = "_online",
        doc = "[`OnlineOptions::evm_chains`](crate::wallet::OnlineOptions::evm_chains) or"
    )]
    #[cfg_attr(not(feature = "_online"), doc = "`OnlineOptions::evm_chains` or")]
    #[cfg_attr(
        feature = "_validation",
        doc = "the `evm_rpc_urls` of [`validate_consignment`](crate::no_wallet::validate_consignment))"
    )]
    #[cfg_attr(
        not(feature = "_validation"),
        doc = "the `evm_rpc_urls` of `validate_consignment`)"
    )]
    #[error("No EVM RPC URL configured for chain ID {chain_id}")]
    NoEvmRpcUrl {
        /// Chain ID of the bridge contract, as committed in the asset's genesis (an
        /// [EIP-1344](https://eips.ethereum.org/EIPS/eip-1344) chain ID, listed for the public
        /// chains at <https://github.com/ethereum-lists/chains>)
        chain_id: u64,
    },

    /// Cannot inflate an asset with unknown o zero amounts
    #[error("Inflation request with no amounts or zero amounts")]
    NoInflationAmounts,

    /// Cannot issue an asset without knowing the amounts
    #[error("Issuance request with no provided amounts")]
    NoIssuanceAmounts,

    /// No keys supplied
    #[error("No keys supplied")]
    NoKeysSupplied,

    /// Cannot allocate assets with zero allocations per UTXO
    #[error("Cannot allocate assets with zero allocations per UTXO")]
    NoMaxAllocationsPerUtxo,

    /// No media found
    #[error("No media found")]
    NoMedia,

    /// Cannot issue an asset with zero mint rights
    #[error("Issuance request with zero mint rights")]
    NoMintRights,

    /// A receive amount policy different from `Whatever` requires a non-zero amount in the invoice
    #[error("The receive amount policy requires a non-zero amount to be specified")]
    NoReceiveAmount,

    /// The asset has a reject list, but no reject list resolver was provided to read it (see
    /// [`validate_consignment_with_resolver`](crate::no_wallet::validate_consignment_with_resolver))
    #[error("No reject list resolver provided to read the asset's reject list")]
    NoRejectListResolver,

    /// Cannot create a wallet with no supported schemas
    #[error("Cannot create a wallet with no supported schemas")]
    NoSupportedSchemas,

    /// No valid transport endpoint found
    #[error("No valid transport endpoint found")]
    NoValidTransportEndpoint,

    /// Trying to perform an online operation with offline wallet
    #[error("Wallet is offline. Hint: call go_online")]
    Offline,

    /// The provided offchain TXID is not the one of a witness transaction in the consignment
    #[error("Offchain TXID {txid} not found in the consignment")]
    OffchainTxidNotFound {
        /// The offchain TXID
        txid: String,
    },

    /// The Online object is needed to perform this operation
    #[error("The Online object is needed to perform this operation")]
    OnlineNeeded,

    /// The proxy operation has expired
    #[error("Operation expired")]
    OperationExpired,

    /// The proxy operation was not found
    #[error("Operation not found")]
    OperationNotFound,

    /// Output created is under the dust limit
    #[error("Output below the dust limit")]
    OutputBelowDustLimit,

    /// Error contacting the RGB proxy
    #[error("Proxy error: {details}")]
    Proxy {
        /// Error details
        details: String,
    },

    /// The proxy rejected a change to immutable operation data
    #[error("Proxy cannot change: {details}")]
    ProxyCannotChange {
        /// Error details
        details: String,
    },

    /// The proxy is draining and doesn't accept new transfers
    #[error("Proxy draining")]
    ProxyDraining,

    /// The proxy doesn't accept any more media for the transfer
    #[error("Proxy doesn't accept so many media")]
    ProxyTooManyMedia,

    /// The signed TX was already released to a recipient, so it can no longer be revoked
    #[error("TX already released")]
    ProxyTxAlreadyReleased,

    /// Error during PSBT inspection
    #[error("Error during PSBT inspection: {details}")]
    PsbtInspection {
        /// Error details
        details: String,
    },

    /// Provided recipient ID has already been used for another transfer
    #[error("Recipient ID already used")]
    RecipientIDAlreadyUsed,

    /// Provided recipient map has duplicated recipient IDs
    #[error("Recipient ID duplicated")]
    RecipientIDDuplicated,

    /// Error contacting the reject list service
    #[error("Reject list service error: {details}")]
    RejectListService {
        /// Error details
        details: String,
    },

    /// Error building a rest client
    #[error("Error building a rest client")]
    RestClientBuild {
        /// Error details
        details: String,
    },

    /// The consistency check failed on a wallet that was just restored from a VSS backup,
    /// meaning the backup itself is inconsistent or older than other wallet state
    ///
    /// ERA fork (review S1/S2): with the `vss` feature this also comes from `Wallet::new`, not
    /// only from `go_online`: a wallet whose restore marker is still there and whose RGB state
    /// cannot be opened gets this instead of [`Error::RgbStockDamaged`], with `details`
    /// `RGB state (<kind>): <details>`, the kind and the details of that error
    /// ([`Error::rgb_stock_damage`] reads the kind back). That refusal is not a verdict on the
    /// backup: a legacy stock may be intact and written by another version of rgb-ops, and then
    /// a newer backup fails the same way, so the advice of this error's message to restore one
    /// does not apply (see [`Error::RgbStockDamaged`]).
    #[error(
        "The restored VSS backup is inconsistent ({details}). The backup is likely stale or was \
         taken mid-operation; restore a newer backup or recover from the original wallet data."
    )]
    RestoredBackupInconsistent {
        /// Error details
        details: String,
    },

    /// Error during RGB inspection
    #[error("Error during RGB inspection: {details}")]
    RgbInspection {
        /// Error details
        details: String,
    },

    /// ERA fork (review S1/S2): the wallet's RGB state cannot be opened, and the wallet is
    /// refused rather than opened without it.
    ///
    /// From `Wallet::new`, for:
    /// - a legacy filesystem stock (`rgb/stash.dat`, `state.dat`, `index.dat`, written by an
    ///   rgb-lib before the stock moved into the database) that does not load or convert: a file
    ///   missing (some but not all three, or none in a wallet that was set up), cut short, longer
    ///   than its content, not decoding, or a legacy index that does not place an operation. It
    ///   is checked before the wallet's database or BDK files are opened, so nothing in the
    ///   wallet directory has been written and `rgb/` is left as it was;
    /// - a stock in the database that misses the contract of an asset the database lists (an
    ///   `rgb/` that vanished before its migration, or a database edited by hand). This is
    ///   checked after the database is opened, so its schema migrations have run.
    ///
    /// Files written by another version of rgb-ops fail the same way while being intact. A host
    /// keeps the directory; it may replace it with a backup only when it can rule out a format
    /// change. A file the system refuses to read (permissions) is `IO`, not this. There is no
    /// integrity check: a legacy file that still decodes is accepted as it is.
    #[error("The wallet's RGB state cannot be opened ({kind}): {details}")]
    RgbStockDamaged {
        /// Which file or contract, and how
        details: String,
        /// One of the codes of [`RgbStockDamage`]: a hint for diagnostics, not a way to tell a
        /// format change from damage (random corruption reads as `cut_short` too)
        kind: String,
    },

    /// The send was cancelled at an earlier attempt to end it: a consignment could not be posted
    /// then (the error returned by that attempt tells why) and the signed TX has been revoked on
    /// the sender proxy, so the send can no longer complete and a new one is needed
    #[error("Send cancelled")]
    SendCancelled,

    /// The proxy's registered signed TX for this operation was previously cleared.
    ///
    /// This is not returned by the wallet: ending a send whose signed TX was cleared returns
    /// [`Error::SendCancelled`]
    #[error("Signed TX was cleared")]
    SignedTxCleared,

    /// The inflation amount exceeds the max possible supply
    #[error("The inflation amount exceeds the max possible supply")]
    TooHighInflationAmounts,

    /// Trying to issue too many assets
    #[error("Trying to issue too many assets")]
    TooHighIssuanceAmounts,

    /// Provided too many cosigners
    #[error("Provided too many cosigners")]
    TooManyCosigners,

    /// PSBT has too many signatures
    #[error("PSBT has too many signatures")]
    TooManySignaturesInPsbt,

    /// The transfer ID has been deleted on the recipient proxy and cannot be reused
    #[error("Transfer ID deleted")]
    TransferIDDeleted,

    /// The transfer ID is already in use by a different operation on the sender proxy
    #[error("Transfer ID in use")]
    TransferIDInUse,

    /// The contract that is linked from or to is not known to the wallet
    #[error("Contract {contract_id} is not known to the wallet")]
    UnknownLinkedContract {
        /// The contract ID
        contract_id: String,
    },

    /// The detected RGB schema is unknown
    #[error("Unknown RGB schema: {schema_id}")]
    UnknownRgbSchema {
        /// RGB schema ID
        schema_id: String,
    },

    /// The PSBT is not of an operation that the wallet has begun: one begun as a dry run doesn't
    /// count, as that saves nothing
    #[error("Unknown transfer: {txid}")]
    UnknownTransfer {
        /// Transfer TXID
        txid: String,
    },

    /// Address reuse is not supported in the requested context
    #[error("Address reuse is not supported: {details}")]
    UnsupportedAddressReuse {
        /// Error details
        details: String,
    },

    /// ERA fork (CC-99): a colored spend this wallet recorded, which the indexer knows, cannot be
    /// completed by `go_online` (`OnlineOptions::complete_unrecorded_spends`).
    ///
    /// Nothing of this spend was written, and the database is unchanged. With `stash-refused`,
    /// spends of the same `go_online` consumed before this one may stay in the stash (the state
    /// of an operation that stopped after its consume, S2 in the fork's `ERA.md`), which the next
    /// `go_online` skips. The same wallet state gives the same answer, so retrying does not help;
    /// `reason` ([`UnrecordedSpendReason`]) says what is in the way.
    #[error("Cannot complete a spend recorded by this wallet (TX {txid}): {reason}")]
    UnrecordedSpend {
        /// ID of the spending transaction
        txid: String,
        /// Why it cannot be completed, one of the codes of [`UnrecordedSpendReason`]
        reason: String,
        /// The batch transfer that recorded the spend (`None` for a drain, or when several records
        /// name the transaction)
        batch_transfer_idx: Option<i32>,
    },

    /// ERA fork (CC-99): the wallet's view of the chain has its coins spent by a transaction this
    /// wallet recorded, but the indexer answers that it does not know that transaction.
    ///
    /// Nothing was written. The indexer may be lagging, or the transaction may have left every
    /// mempool after the wallet applied it locally; a later `go_online` can succeed.
    #[error("The indexer does not know a spend recorded by this wallet (TX {txid})")]
    UnrecordedSpendUnseen {
        /// ID of the spending transaction
        txid: String,
        /// The batch transfer that recorded the spend (`None` for a drain)
        batch_transfer_idx: Option<i32>,
    },

    /// The backup version is not supported
    #[error("Backup version not supported")]
    UnsupportedBackupVersion {
        /// Backup version
        version: String,
    },

    /// The schema doesn't support burn transitions
    #[error("Burn not supported")]
    UnsupportedBurn {
        /// Asset schema
        asset_schema: AssetSchema,
    },

    /// The schema doesn't support inflate transitions
    #[error("Inflation not supported")]
    UnsupportedInflation {
        /// Asset schema
        asset_schema: AssetSchema,
    },

    /// The given layer 1 is not supported
    #[error("Layer 1 {layer_1} is not supported")]
    UnsupportedLayer1 {
        /// Layer 1
        layer_1: String,
    },

    /// The schema doesn't support link transitions
    #[error("Link not supported")]
    UnsupportedLink {
        /// Asset schema
        asset_schema: AssetSchema,
    },

    /// The schema doesn't support mint transitions
    #[error("Mint not supported")]
    UnsupportedMint {
        /// Asset schema
        asset_schema: AssetSchema,
    },

    /// The given schema is not supported
    #[error("Schema {asset_schema} is not supported")]
    UnsupportedSchema {
        /// Asset schema
        asset_schema: AssetSchema,
    },

    /// The given transport type is not supported
    #[error("Transport type is not supported")]
    UnsupportedTransportType,

    /// The wallet manifest version is not supported
    #[error("Wallet manifest version not supported")]
    UnsupportedWalletManifestVersion {
        /// Wallet manifest version
        version: String,
    },

    /// Another wallet instance owns the directory
    #[error("Wallet directory is already open: {path}")]
    WalletAlreadyOpen {
        /// The wallet directory path
        path: String,
    },

    /// VSS authentication failed
    #[error("VSS authentication failed: {details}")]
    VssAuth {
        /// Error details
        details: String,
    },

    /// VSS backup not found on server
    #[error("VSS backup not found")]
    VssBackupNotFound,

    /// ERA fork: the VSS server marks the backup as unencrypted, and the restore expects an
    /// encrypted one (encryption is enabled in its config, the default). Only decrypting
    /// authenticates a backup: an unencrypted one could be anything the server likes.
    #[error("The VSS backup is not encrypted")]
    VssBackupUnencrypted,

    /// VSS server communication error
    #[error("VSS error: {details}")]
    VssError {
        /// Error details
        details: String,
    },

    /// VSS version conflict (concurrent modification)
    #[error("VSS version conflict: {details}")]
    VssVersionConflict {
        /// Error details
        details: String,
    },

    /// The specified wallet directory already exists
    #[error("The specified wallet directory already exists: {path}")]
    WalletDirAlreadyExists {
        /// The directory path
        path: String,
    },

    /// A restore was interrupted; restore the backup again
    #[error("Wallet restore is incomplete; restore the backup again: {path}")]
    WalletRestoreIncomplete {
        /// The wallet directory path
        path: String,
    },

    /// A wallet setting fixed when the wallet was created has been given a different value
    #[error(
        "Wallet setting '{setting}' cannot be changed: the wallet was created with '{expected}', got '{provided}'"
    )]
    WalletSettingMismatch {
        /// The setting name
        setting: String,
        /// The value the wallet was created with
        expected: String,
        /// The value that has been provided
        provided: String,
    },

    /// The requested operation cannot be processed by a watch-only wallet
    #[error("Operation not allowed on watch only wallet")]
    WatchOnly,

    /// The PSBT belongs to a different kind of operation than the expected one
    #[error("PSBT belongs to a different operation: {txid}")]
    WrongOperation {
        /// TXID of the PSBT
        txid: String,
    },

    /// The provided password is incorrect
    #[error("The provided password is incorrect")]
    WrongPassword,
}

// ERA fork (CC-99): what `details` of an Inconsistency ends with when the consistency check
// refused to complete an unrecorded spend
const INCONSISTENCY_REASON_PREFIX: &str = "; reason=";

// ERA fork (review S1/S2): what `details` of a RestoredBackupInconsistent starts with when
// `Wallet::new` could not open the RGB state of a wallet just restored from a VSS backup
pub(crate) const RESTORED_RGB_STATE_PREFIX: &str = "RGB state (";

impl Error {
    /// ERA fork (CC-99): why the consistency check of `go_online` with
    /// `OnlineOptions::complete_unrecorded_spends` refused, as [`Error::Inconsistency`] or
    /// [`Error::RestoredBackupInconsistent`], to complete this wallet's spends.
    ///
    /// `None` for every other error, and for an inconsistency found without that option or by a
    /// check other than the one of spent coins.
    pub fn inconsistency_reason(&self) -> Option<InconsistencyReason> {
        match self {
            Error::Inconsistency { details } | Error::RestoredBackupInconsistent { details } => {
                let (_, code) = details.rsplit_once(INCONSISTENCY_REASON_PREFIX)?;
                InconsistencyReason::from_code(code)
            }
            _ => None,
        }
    }

    /// ERA fork (review S1/S2): how the RGB state failed to open, from [`Error::RgbStockDamaged`]
    /// or from the [`Error::RestoredBackupInconsistent`] that `Wallet::new` returns for it on a
    /// wallet just restored from a VSS backup (`details` starting `RGB state (<kind>): `).
    ///
    /// `None` for every other error, including a restored backup that failed the consistency
    /// check at `go_online`.
    pub fn rgb_stock_damage(&self) -> Option<RgbStockDamage> {
        match self {
            Error::RgbStockDamaged { kind, .. } => RgbStockDamage::from_code(kind),
            Error::RestoredBackupInconsistent { details } => {
                let (kind, _) = details
                    .strip_prefix(RESTORED_RGB_STATE_PREFIX)?
                    .split_once("): ")?;
                RgbStockDamage::from_code(kind)
            }
            _ => None,
        }
    }

    // ERA fork (CC-99): the inconsistency the completion refuses with, the upstream details
    // followed by the spending TXs and the reason; online only, as is the completion
    #[cfg(any(feature = "electrum", feature = "esplora"))]
    pub(crate) fn unrecorded_inconsistency(
        details: String,
        spenders: &[String],
        reason: InconsistencyReason,
    ) -> Self {
        Error::Inconsistency {
            details: format!(
                "{details}; spenders: {spenders:?}{INCONSISTENCY_REASON_PREFIX}{}",
                reason.code()
            ),
        }
    }
}

/// ERA fork (review S1/S2): how the RGB state failed to open (the `kind` of
/// [`Error::RgbStockDamaged`]). A diagnostic hint only: every kind can come from files another
/// version of rgb-ops wrote as well as from damage. The codes are those of the fork's file stock
/// (CC-101), which the bridge already maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RgbStockDamage {
    /// A legacy stock file missing (some but not all three, or all three in a wallet that was set
    /// up), or the contract of an asset missing from the stock
    Missing,
    /// A legacy file that runs out of bytes before its content ends
    CutShort,
    /// A legacy file with bytes after its content
    Trailing,
    /// A legacy file whose content does not decode, or a legacy stock that does not convert
    Undecodable,
    /// A legacy stock file that is not a regular file, or `rgb` that is not a directory (a
    /// symbolic link is neither)
    NotAFile,
}

impl RgbStockDamage {
    /// The stable code of the kind.
    pub fn code(&self) -> &'static str {
        match self {
            RgbStockDamage::Missing => "missing",
            RgbStockDamage::CutShort => "cut_short",
            RgbStockDamage::Trailing => "trailing",
            RgbStockDamage::Undecodable => "undecodable",
            RgbStockDamage::NotAFile => "not_a_file",
        }
    }

    /// The kind with this code, if any.
    pub fn from_code(code: &str) -> Option<Self> {
        [
            RgbStockDamage::Missing,
            RgbStockDamage::CutShort,
            RgbStockDamage::Trailing,
            RgbStockDamage::Undecodable,
            RgbStockDamage::NotAFile,
        ]
        .into_iter()
        .find(|k| k.code() == code)
    }

    /// The error for this kind of refusal.
    #[cfg(feature = "wallet")]
    pub(crate) fn error(self, details: String) -> Error {
        Error::RgbStockDamaged {
            details,
            kind: self.code().to_string(),
        }
    }
}

/// ERA fork (CC-99): why coins of this wallet that its view of the chain has spent could not be
/// attributed to a spend this wallet can complete (see [`Error::inconsistency_reason`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InconsistencyReason {
    /// A coin is spent by a transaction this wallet has no record of: another install of the
    /// wallet spent it, or this copy is older than the operation that did
    SpenderNotRecorded,
    /// A coin has no spender in the wallet's view of the chain: the transaction that created it
    /// was replaced or reorganized away, and the coin holds something (an allocation, a blind or
    /// witness receive, a reservation), or a transfer of this wallet still in play names that
    /// transaction, or the wallet's view of the chain never had it. An empty coin of a transaction
    /// that view had and no longer holds, which no such transfer names, is not refused but marked
    /// as not existing (CC-115, the fork's `ERA.md`, section 9)
    NoCanonicalSpender,
    /// A colored output of a spend this wallet recorded was spent by a transaction it has no
    /// record of
    LaterSpendUnrecorded,
}

impl InconsistencyReason {
    /// The stable code of the reason.
    pub fn code(&self) -> &'static str {
        match self {
            InconsistencyReason::SpenderNotRecorded => "spender-not-recorded",
            InconsistencyReason::NoCanonicalSpender => "no-canonical-spender",
            InconsistencyReason::LaterSpendUnrecorded => "later-spend-unrecorded",
        }
    }

    /// The reason with this code, if any.
    pub fn from_code(code: &str) -> Option<Self> {
        [
            InconsistencyReason::SpenderNotRecorded,
            InconsistencyReason::NoCanonicalSpender,
            InconsistencyReason::LaterSpendUnrecorded,
        ]
        .into_iter()
        .find(|r| r.code() == code)
    }
}

/// ERA fork (CC-99): why a spend this wallet recorded, which the indexer knows, cannot be
/// completed (the `reason` of [`Error::UnrecordedSpend`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnrecordedSpendReason {
    /// The transfer that recorded it is `Failed`
    TransferFailed,
    /// The transfer that recorded it is in a status that is committed together with its spent
    /// inputs (`WaitingConfirmations`, `Settled`), or the drain that recorded it is no longer
    /// pending
    UnexpectedStatus,
    /// More than one record names the transaction
    RecordAmbiguous,
    /// The record is of an operation the completion does not handle (an inflation, a burn, a link,
    /// or a vanilla transaction other than a drain)
    RecordKindUnsupported,
    /// The transfer's saved data (`transfers/<txid>/`) is missing or cannot be read
    TransferDataMissing,
    /// The transfer's saved data or reservations do not match the transaction
    RecordMismatch,
    /// The RGB stash refused the transfer's state transitions
    StashRefused,
    /// Reserved for the fork's series on UTEXO's `-bfa` bases, never produced on this one: the
    /// batch belongs to an operation of UTEXO's own flows (a color-prepare or PSBT operation),
    /// which completes it itself
    ExternalOperation,
}

impl UnrecordedSpendReason {
    /// The stable code of the reason.
    pub fn code(&self) -> &'static str {
        match self {
            UnrecordedSpendReason::TransferFailed => "transfer-failed",
            UnrecordedSpendReason::UnexpectedStatus => "unexpected-status",
            UnrecordedSpendReason::RecordAmbiguous => "record-ambiguous",
            UnrecordedSpendReason::RecordKindUnsupported => "record-kind-unsupported",
            UnrecordedSpendReason::TransferDataMissing => "transfer-data-missing",
            UnrecordedSpendReason::RecordMismatch => "record-mismatch",
            UnrecordedSpendReason::StashRefused => "stash-refused",
            UnrecordedSpendReason::ExternalOperation => "external-operation",
        }
    }

    /// The reason with this code, if any.
    pub fn from_code(code: &str) -> Option<Self> {
        [
            UnrecordedSpendReason::TransferFailed,
            UnrecordedSpendReason::UnexpectedStatus,
            UnrecordedSpendReason::RecordAmbiguous,
            UnrecordedSpendReason::RecordKindUnsupported,
            UnrecordedSpendReason::TransferDataMissing,
            UnrecordedSpendReason::RecordMismatch,
            UnrecordedSpendReason::StashRefused,
            UnrecordedSpendReason::ExternalOperation,
        ]
        .into_iter()
        .find(|r| r.code() == code)
    }
}

#[cfg(feature = "_validation")]
#[derive(Debug, thiserror::Error)]
pub(crate) enum IndexerError {
    #[cfg(feature = "bitcoind_validation")]
    #[error("Bitcoind error: {0}")]
    Bitcoind(#[from] BitcoindRpcError),

    #[cfg(feature = "electrum_validation")]
    #[error("Electrum error: {0}")]
    Electrum(#[from] ElectrumError),

    #[cfg(feature = "esplora_validation")]
    #[error("Esplora error: {0}")]
    Esplora(#[from] EsploraError),
}

#[cfg(feature = "wallet")]
#[derive(Debug, thiserror::Error)]
pub(crate) enum InternalError {
    #[cfg(feature = "_online")]
    #[error("API error: {0}")]
    Api(#[from] reqwest::Error),

    #[error("Base64 decode error: {0}")]
    Base64Decode(#[from] base64::DecodeError),

    #[error("Error from bdk adding UTXOs: {0}")]
    BdkAddUtxoError(#[from] bdk_wallet::tx_builder::AddUtxoError),

    #[error("Error from bdk descriptor: {0}")]
    BdkDescriptorError(#[from] bdk_wallet::descriptor::DescriptorError),

    #[error("Error from bdk extracting TX: {0}")]
    BdkExtractTxError(String),

    #[error("Error from bdk signing: {0}")]
    BdkSignerError(#[from] bdk_wallet::signer::SignerError),

    #[error("Error creating RGB commitment: {0}")]
    Commit(String),

    #[error("Confinement error: {0}")]
    Confinement(#[from] amplify::confinement::Error),

    #[error("Consensus decode error: {0}")]
    ConsensusDecode(#[from] bitcoin::consensus::encode::Error),

    #[error("Consensus encode error: {0}")]
    ConsensusEncode(#[from] bitcoin::io::Error),

    #[error("From slice error: {0}")]
    FromSlice(#[from] amplify::FromSliceError),

    #[error("Hash error: {0}")]
    HashError(#[from] scrypt::password_hash::phc::Error),

    #[error("Hex decode error: {0}")]
    HexDecode(#[from] bitcoin::hashes::hex::HexToArrayError),

    #[error("Infallible error: {0}")]
    Infallible(#[from] std::convert::Infallible),

    #[error("Miniscript error: {0}")]
    Miniscript(#[from] bdk_wallet::miniscript::Error),

    #[error("Parse int error: {0}")]
    ParseInt(#[from] std::num::ParseIntError),

    #[error("Parse network error: {0}")]
    ParseNetwork(#[from] bitcoin::network::ParseNetworkError),

    #[error("PSBT parse error: {0}")]
    PsbtParse(#[from] bdk_wallet::bitcoin::psbt::PsbtParseError),

    #[error("RGB load error: {0}")]
    RgbLoad(#[from] rgbstd::containers::LoadError),

    #[error("RGB PSBT error: {0}")]
    RgbPsbtError(String),

    #[error("Seal parse error: {0}")]
    SealParse(#[from] rgbstd::txout::explicit::ParseError),

    #[error("Serde JSON error: {0}")]
    SerdeJSON(#[from] serde_json::Error),

    #[error("Strip prefix error: {0}")]
    StripPrefix(#[from] std::path::StripPrefixError),

    #[error("System time error: {0}")]
    SystemTime(#[from] std::time::SystemTimeError),

    #[error("Unexpected error")]
    Unexpected,

    #[error("Zip error: {0}")]
    ZipError(#[from] zip::result::ZipError),
}

#[cfg(feature = "wallet")]
impl From<bdk_wallet::keys::bip39::Error> for Error {
    fn from(e: bdk_wallet::keys::bip39::Error) -> Self {
        Error::InvalidMnemonic {
            details: e.to_string(),
        }
    }
}

#[cfg(feature = "wallet")]
impl From<bdk_wallet::bitcoin::bip32::Error> for Error {
    fn from(e: bdk_wallet::bitcoin::bip32::Error) -> Self {
        Error::InvalidPubkey {
            details: e.to_string(),
        }
    }
}

impl From<PsbtParseError> for Error {
    fn from(e: PsbtParseError) -> Self {
        Error::InvalidPsbt {
            details: e.to_string(),
        }
    }
}

#[cfg(feature = "_validation")]
impl From<IndexerError> for Error {
    fn from(e: IndexerError) -> Self {
        Error::Indexer {
            details: e.to_string(),
        }
    }
}

#[cfg(feature = "_validation")]
impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        Error::RestClientBuild {
            details: e.to_string(),
        }
    }
}

#[cfg(feature = "wallet")]
impl From<bdk_wallet::bitcoin::psbt::ExtractTxError> for InternalError {
    fn from(e: bdk_wallet::bitcoin::psbt::ExtractTxError) -> Self {
        InternalError::BdkExtractTxError(e.to_string())
    }
}

#[cfg(feature = "wallet")]
impl From<psrgbt::CommitError> for InternalError {
    fn from(e: psrgbt::CommitError) -> Self {
        InternalError::Commit(e.to_string())
    }
}

#[cfg(feature = "wallet")]
impl From<psrgbt::RgbPsbtError> for InternalError {
    fn from(e: psrgbt::RgbPsbtError) -> Self {
        InternalError::RgbPsbtError(e.to_string())
    }
}

#[cfg(feature = "wallet")]
impl From<psrgbt::OpretKeyError> for InternalError {
    fn from(e: psrgbt::OpretKeyError) -> Self {
        InternalError::RgbPsbtError(e.to_string())
    }
}

#[cfg(feature = "wallet")]
impl From<psrgbt::MpcPsbtError> for InternalError {
    fn from(e: psrgbt::MpcPsbtError) -> Self {
        InternalError::RgbPsbtError(e.to_string())
    }
}

impl From<ClaimResolverError> for Error {
    fn from(e: ClaimResolverError) -> Self {
        match e {
            ClaimResolverError::WrongChainId { expected, actual } => {
                Error::EvmChainIdMismatch { expected, actual }
            }
            ClaimResolverError::Unconfirmed(opid) => Error::MintLockNotFound {
                opid: opid.to_string(),
            },
            ClaimResolverError::ResolverIssue(details) => Error::Network { details },
            // only the claims the validation asked about get resolved
            e @ ClaimResolverError::Validation(_) => Error::Internal {
                details: format!("unexpected claim resolution error: {e}"),
            },
        }
    }
}

#[cfg(feature = "wallet")]
impl<E: std::error::Error> From<StockError<&DbTxn, E>> for Error {
    fn from(e: StockError<&DbTxn, E>) -> Self {
        match e {
            // the stock store is rgb-lib's own database layer, so its failures
            // already are `Error`s and get reported as-is
            StockError::Store(e) => e,
            // failures reported by the witness resolver, i.e. by the indexer
            StockError::Resolver(details) => Error::Indexer { details },
            StockError::WitnessUnresolved(txid, e) => Error::Indexer {
                details: format!("cannot resolve witness {txid}: {e}"),
            },
            // anything else is invalid input or inconsistent RGB data, which
            // can only happen in case of a bug
            e => Error::Internal {
                details: format!("Stock err: {e}"),
            },
        }
    }
}

impl From<rgbinvoice::TransportParseError> for Error {
    fn from(e: rgbinvoice::TransportParseError) -> Self {
        Error::InvalidTransportEndpoint {
            details: e.to_string(),
        }
    }
}

#[cfg(feature = "wallet")]
impl From<bdk_wallet::LoadError> for Error {
    fn from(e: bdk_wallet::LoadError) -> Self {
        match e {
            bdk_wallet::LoadError::Mismatch(bdk_wallet::LoadMismatch::Genesis { .. }) => {
                Error::BitcoinNetworkMismatch
            }
            // the remaining variants all mean the persisted data does not match what the wallet
            // was asked to load
            _ => Error::Internal {
                details: e.to_string(),
            },
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::IO {
            details: e.to_string(),
        }
    }
}

#[cfg(feature = "wallet")]
impl From<InternalError> for Error {
    fn from(e: InternalError) -> Self {
        Error::Internal {
            details: e.to_string(),
        }
    }
}

#[cfg(feature = "wallet")]
impl From<sea_orm::DbErr> for Error {
    fn from(e: sea_orm::DbErr) -> Self {
        Error::Database {
            details: e.to_string(),
        }
    }
}

#[cfg(feature = "wallet")]
impl From<rgbstd::contract::BuilderError> for Error {
    fn from(e: rgbstd::contract::BuilderError) -> Self {
        Error::Internal {
            details: e.to_string(),
        }
    }
}

#[cfg(all(test, feature = "wallet"))]
mod tests {
    use super::*;

    const FAKE_PSBT: &str = "cHNidP8BAF4CAAAAATQi69UHNVN1H3GVJyjCt2qx9Xsmt56SLSMwGM/GQxgBAQAAAAD9////AfQBAAAAAAAAIlEgoK74YaTaHlE4t4tfisItYxVkOmBakMt96x+kMAS6ArcZCgAAAAEBK+gDAAAAAAAAIlEgjWk7HP1AQKe/fp/RWQmQzRsfIQWHq+fWUteGf/YfEy0hFoJzo2OMevtseGK/uBkC+bautE/IgnmbDCz6eMojamp4GQA39GtzVgAAgB+fDIAAAACAAAAAAAAAAAABFyCCc6NjjHr7bHhiv7gZAvm2rrRPyIJ5mwws+njKI2pqeAAA";

    #[test]
    fn from_error() {
        // NotFound error
        let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "file not found");
        let err = Error::from(io_err);
        assert_matches!(err, Error::IO { details } if details.contains("file not found"));

        // Unexpected error
        let internal = InternalError::Unexpected;
        let err = Error::from(internal);
        assert_matches!(err, Error::Internal { details } if details == "Unexpected error");

        // Bip39 error
        let bip39_err = bdk_wallet::keys::bip39::Error::BadWordCount(5);
        let err = Error::from(bip39_err);
        assert_matches!(err, Error::InvalidMnemonic { details } if !details.is_empty());

        // Bip32 error
        let bip32_err = bdk_wallet::bitcoin::bip32::Error::CannotDeriveFromHardenedKey;
        let err = Error::from(bip32_err);
        assert_matches!(err, Error::InvalidPubkey { details } if !details.is_empty());

        // BuilderError error
        let err = rgbstd::contract::BuilderError::InvalidStateField(FieldName::from("test"));
        let err = Error::from(err);
        assert_matches!(err, Error::Internal { details } if !details.is_empty());

        // DescriptorError error
        let err = bdk_wallet::descriptor::DescriptorError::InvalidDescriptorCharacter(0);
        let err = Error::from(InternalError::from(err));
        assert_matches!(err, Error::Internal { details } if !details.is_empty());

        // LoadError genesis mismatch maps to a bitcoin network mismatch
        let err = bdk_wallet::LoadError::Mismatch(bdk_wallet::LoadMismatch::Genesis {
            loaded: BlockHash::from_byte_array([0; 32]),
            expected: BlockHash::from_byte_array([1; 32]),
        });
        let err = Error::from(err);
        assert_matches!(err, Error::BitcoinNetworkMismatch);

        // other LoadError variants map to an internal error
        let err = Error::from(bdk_wallet::LoadError::MissingNetwork);
        assert_matches!(err, Error::Internal { details } if !details.is_empty());

        // IndexerError error
        #[cfg(feature = "bitcoind")]
        {
            let err = IndexerError::Bitcoind(BitcoindRpcError::ReturnedError(s!("boom")));
            let err = Error::from(err);
            assert_matches!(err, Error::Indexer { details } if !details.is_empty());
        }
        #[cfg(feature = "electrum")]
        {
            let err = IndexerError::Electrum(ElectrumError::MissingDomain);
            let err = Error::from(err);
            assert_matches!(err, Error::Indexer { details } if !details.is_empty());
        }
        #[cfg(feature = "esplora")]
        {
            let err = IndexerError::Esplora(EsploraError::InvalidResponse);
            let err = Error::from(err);
            assert_matches!(err, Error::Indexer { details } if !details.is_empty());
        }
    }

    #[test]
    fn from_internal_error() {
        // SerdeJSON error
        let serde_err = serde_json::from_str::<serde_json::Value>("not json").unwrap_err();
        let msg = serde_err.to_string();
        let internal = InternalError::from(serde_err);
        assert_matches!(
            internal,
            InternalError::SerdeJSON(ref e) if e.to_string() == msg
        );

        // StripPrefix error
        let strip_err = Path::new("foo").strip_prefix("bar").unwrap_err();
        let msg = strip_err.to_string();
        let internal = InternalError::from(strip_err);
        assert_matches!(
            internal,
            InternalError::StripPrefix(ref e) if e.to_string() == msg
        );

        // ConsensusDecode error
        let err = BdkTransaction::consensus_decode_from_finite_reader(&mut &[][..]).unwrap_err();
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::ConsensusDecode(ref e) if !e.to_string().is_empty());

        // ConsensusEncode error
        let err = bitcoin::io::Error::from(bitcoin::io::ErrorKind::UnexpectedEof);
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::ConsensusEncode(ref e) if !e.to_string().is_empty());

        // HexDecode error
        let err = Txid::from_str("not hex").unwrap_err();
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::HexDecode(ref e) if !e.to_string().is_empty());

        // Miniscript error
        let err = Descriptor::<DescriptorPublicKey>::from_str("not a descriptor").unwrap_err();
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::Miniscript(ref e) if !e.to_string().is_empty());

        // ParseInt error
        let err = "not a number".parse::<u64>().unwrap_err();
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::ParseInt(ref e) if !e.to_string().is_empty());

        // ParseNetwork error
        let err = BdkNetwork::from_str("not a network").unwrap_err();
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::ParseNetwork(ref e) if !e.to_string().is_empty());

        // ExtractTxError error
        let psbt = Psbt::from_str(FAKE_PSBT).unwrap();
        let err = bdk_wallet::bitcoin::psbt::ExtractTxError::SendingTooMuch { psbt };
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::BdkExtractTxError(ref e) if !e.is_empty());

        // RgbPsbtError error
        let err = psrgbt::RgbPsbtError::NoContracts;
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::RgbPsbtError(ref e) if !e.is_empty());

        // OpretKeyError error
        let err = psrgbt::OpretKeyError::NoCommitment;
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::RgbPsbtError(ref e) if !e.is_empty());

        // MpcPsbtError error
        let err = psrgbt::MpcPsbtError::KeyAlreadyPresent;
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::RgbPsbtError(ref e) if !e.is_empty());

        // CommitError error
        let err = psrgbt::CommitError::Rgb(psrgbt::RgbPsbtError::NoContracts);
        let err = InternalError::from(err);
        assert_matches!(err, InternalError::Commit(ref e) if !e.is_empty());
    }
}
