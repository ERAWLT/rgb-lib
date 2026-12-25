//! ERA fork: a scripted Esplora indexer and RGB proxy, for wallet tests that need a chain without
//! the regtest services.
//!
//! One local HTTP server answers the Esplora API rgb-lib and BDK use (blocks, script hash
//! histories, transactions, their status and spends, broadcast, fee estimates) from an in-memory
//! chain, and the RGB proxy's JSON-RPC (protocol 1.0) at [`PROXY_PATH`]. Transactions are what the wallets under
//! test broadcast plus funding transactions the test makes up; nothing checks signatures or
//! amounts, since only the wallet reads this chain. Blocks are mined when the test says so.
//!
//! What makes it scripted rather than a mock of one request:
//! - a fault answers the next matching requests with a status of the test's choice, optionally
//!   after the request took effect (a relayed `POST /tx` whose answer is lost);
//! - a withheld transaction is one the indexer does not know (never listed, looked up as unknown,
//!   never mined) until the test releases it: a broadcast that never reached the network, or a
//!   donation its recipient broadcasts later;
//! - an evicted transaction is gone from every mempool, and so is a replaced one, whose
//!   replacement spends the same coins; either can be broadcast again later;
//! - every request is logged, and one no route answers is recorded as unmatched, which
//!   [`ScriptedChain::assert_all_matched`] (and dropping the chain) turns into a test failure, so
//!   a dependency upgrade that changes what the wallet asks shows up instead of silently covering
//!   less.

use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use bdk_wallet::bitcoin::{
    Amount, BlockHash, Network, OutPoint, ScriptBuf, Sequence, Transaction, TxIn, TxOut, Txid,
    Witness,
    absolute::LockTime,
    consensus::{deserialize, serialize},
    constants::genesis_block,
    hashes::{Hash, sha256, sha256d},
    transaction::Version,
};
use serde_json::{Value as Json, json};

// (explicit: the test module imports it with the electrum feature only, and the app builds
// without it)
use crate::wallet::utils::recipient_id_from_script_buf;

/// Where the scripted RGB proxy answers.
pub(crate) const PROXY_PATH: &str = "/json-rpc";
/// ERA fork: where the chain serves a forwarder (`OnlineOptions::forwarder_url`), whose path holds
/// the session's secret in production. It relays to the chain's own RGB proxy only.
pub(crate) const FORWARDER_PATH: &str = "/session-6c1f0e/rgb";

const BLOCK_INTERVAL: u64 = 600;
const PAGE: usize = 25;

struct Block {
    hash: BlockHash,
    time: u64,
    txids: Vec<Txid>,
}

struct Fault {
    method: String,
    path: String,
    status: u16,
    // the request takes effect before the fault answers
    relay: bool,
    remaining: usize,
    body: String,
}

/// The scripted RGB proxy (protocol 1.0, as rgb-lib beta.8 speaks it): it takes every invoice and
/// transfer, asks for no proof of work, and answers a sender's `ack.get` with the ACKs the test set
/// for its recipients, signed with the recipient keys the test holds (see
/// [`ScriptedChain::recipient_key`]).
#[derive(Default)]
struct Proxy {
    // the ACK (or NACK) the test set, by recipient ID
    acks: HashMap<String, bool>,
    // the Ed25519 keys of the recipients the test made, by recipient ID
    recipient_keys: HashMap<String, ed25519_dalek::SigningKey>,
    // posted transfers: transfer ID -> (invoice ID, consignment hash)
    posted: HashMap<String, (String, String)>,
    methods: Vec<String>,
    // (method, the whole JSON-RPC answer, answers left): what the test has the proxy answer
    // instead of serving the method (an error of the proxy's own, an answer without a result)
    answers: Vec<(String, Json, usize)>,
}

/// ERA fork: what the scripted forwarder was given, and what it is told to refuse.
#[derive(Default)]
struct Forwarder {
    // (X-Era-Forward-Target, X-Era-Forward-Kind, JSON-RPC method) of every request
    forwarded: Vec<(String, String, String)>,
    // the methods of the proxy requests that reached the proxy without the forwarder
    direct: Vec<String>,
    // (method, X-Era-Forward-Refused, refusals left)
    refusals: Vec<(String, String, usize)>,
}

/// The JSON-RPC method of a proxy request, in a JSON body or a multipart one.
fn rpc_method(content_type: &str, body: &[u8]) -> String {
    if content_type.starts_with("application/json") {
        serde_json::from_slice::<Json>(body)
            .ok()
            .and_then(|request| request["method"].as_str().map(str::to_string))
            .unwrap_or_default()
    } else {
        multipart_fields(content_type, body)
            .get("method")
            .cloned()
            .unwrap_or_default()
    }
}

impl Proxy {
    /// The recipient a posted transfer is for.
    fn recipient_of(&self, invoice_id: &str) -> Option<String> {
        self.recipient_keys
            .iter()
            .find(|(recipient_id, sk)| {
                crate::encryption::invoice_id(
                    recipient_id,
                    &hex::encode(sk.verifying_key().to_bytes()),
                ) == invoice_id
            })
            .map(|(recipient_id, _)| recipient_id.clone())
    }

    /// `ack.get`: the ACKs the test set for the recipients of `transfer_ids`, each signed with
    /// its recipient's key over `transfer_id ‖ ack ‖ consignment_hash`.
    fn acks_of(&self, transfer_ids: &[String]) -> Json {
        let mut acks = serde_json::Map::new();
        let mut signatures = serde_json::Map::new();
        for transfer_id in transfer_ids {
            let Some((invoice_id, consignment_hash)) = self.posted.get(transfer_id) else {
                continue;
            };
            let Some(recipient_id) = self.recipient_of(invoice_id) else {
                continue;
            };
            let Some(ack) = self.acks.get(&recipient_id) else {
                continue;
            };
            let message = format!("{transfer_id}{ack}{consignment_hash}");
            let digest = crate::encryption::sha256_digest(message.as_bytes());
            let sk = &self.recipient_keys[&recipient_id];
            let signature = crate::encryption::sign_ed25519(sk, &digest);
            acks.insert(transfer_id.clone(), json!(ack));
            signatures.insert(transfer_id.clone(), json!(hex::encode(signature)));
        }
        json!({"acks": acks, "signatures": signatures})
    }
}

struct State {
    blocks: Vec<Block>,
    mempool: Vec<Txid>,
    txs: HashMap<Txid, Transaction>,
    confirmed_at: HashMap<Txid, u32>,
    // outputs the chain never saw created: the inputs of funding transactions
    foreign: HashMap<OutPoint, TxOut>,
    withheld: HashSet<Txid>,
    // transactions that left every mempool (evicted or replaced), kept to be readmitted
    evicted: HashMap<Txid, Transaction>,
    withhold_broadcasts: usize,
    faults: Vec<Fault>,
    log: Vec<String>,
    unmatched: Vec<String>,
    proxy: Proxy,
    forwarder: Forwarder,
    // the chain's own address, the proxy target the forwarder relays to
    addr: Option<SocketAddr>,
    funding_nonce: u32,
}

impl State {
    fn new() -> Self {
        let genesis = genesis_block(Network::Regtest);
        Self {
            blocks: vec![Block {
                hash: genesis.block_hash(),
                time: genesis.header.time as u64,
                txids: vec![],
            }],
            mempool: vec![],
            txs: HashMap::new(),
            confirmed_at: HashMap::new(),
            foreign: HashMap::new(),
            withheld: HashSet::new(),
            evicted: HashMap::new(),
            withhold_broadcasts: 0,
            faults: vec![],
            log: vec![],
            unmatched: vec![],
            proxy: Proxy::default(),
            forwarder: Forwarder::default(),
            addr: None,
            funding_nonce: 0,
        }
    }

    fn tip(&self) -> u32 {
        (self.blocks.len() - 1) as u32
    }

    fn visible(&self, txid: &Txid) -> bool {
        self.txs.contains_key(txid) && !self.withheld.contains(txid)
    }

    fn prevout(&self, outpoint: &OutPoint) -> Option<TxOut> {
        if let Some(txout) = self.foreign.get(outpoint) {
            return Some(txout.clone());
        }
        self.txs
            .get(&outpoint.txid)
            .and_then(|tx| tx.output.get(outpoint.vout as usize).cloned())
    }

    fn status_json(&self, txid: &Txid) -> Json {
        match self.confirmed_at.get(txid) {
            Some(height) => {
                let block = &self.blocks[*height as usize];
                json!({
                    "confirmed": true,
                    "block_height": height,
                    "block_hash": block.hash.to_string(),
                    "block_time": block.time,
                })
            }
            None => json!({"confirmed": false}),
        }
    }

    fn tx_json(&self, txid: &Txid) -> Json {
        let tx = &self.txs[txid];
        let mut value_in = 0u64;
        let vin: Vec<Json> = tx
            .input
            .iter()
            .map(|input| {
                let prevout = self.prevout(&input.previous_output);
                if let Some(prevout) = &prevout {
                    value_in += prevout.value.to_sat();
                }
                json!({
                    "txid": input.previous_output.txid.to_string(),
                    "vout": input.previous_output.vout,
                    "prevout": prevout.map(|p| json!({
                        "value": p.value.to_sat(),
                        "scriptpubkey": hex::encode(p.script_pubkey.as_bytes()),
                    })),
                    "scriptsig": hex::encode(input.script_sig.as_bytes()),
                    "witness": input.witness.iter().map(hex::encode).collect::<Vec<_>>(),
                    "sequence": input.sequence.0,
                    "is_coinbase": false,
                })
            })
            .collect();
        let value_out: u64 = tx.output.iter().map(|o| o.value.to_sat()).sum();
        json!({
            "txid": txid.to_string(),
            "version": tx.version.0,
            "locktime": tx.lock_time.to_consensus_u32(),
            "vin": vin,
            "vout": tx.output.iter().map(|o| json!({
                "value": o.value.to_sat(),
                "scriptpubkey": hex::encode(o.script_pubkey.as_bytes()),
            })).collect::<Vec<_>>(),
            "size": serialize(tx).len(),
            "weight": tx.weight().to_wu(),
            "status": self.status_json(txid),
            "fee": value_in.saturating_sub(value_out),
        })
    }

    fn block_json(&self, height: u32) -> Json {
        let block = &self.blocks[height as usize];
        json!({
            "id": block.hash.to_string(),
            "height": height,
            "version": 0x2000_0000,
            "timestamp": block.time,
            "tx_count": block.txids.len() + 1,
            "size": 285,
            "weight": 1140,
            "merkle_root": "0000000000000000000000000000000000000000000000000000000000000000",
            "previousblockhash": height
                .checked_sub(1)
                .map(|h| self.blocks[h as usize].hash.to_string()),
            "mediantime": block.time,
            "nonce": 0,
            "bits": 0x207f_ffff,
            "difficulty": 0.0,
        })
    }

    /// The visible transactions that pay to or spend from a script, as Esplora lists them:
    /// the mempool first, newest first, then the confirmed ones, newest first.
    fn history(&self, scripthash: &str) -> (Vec<Txid>, Vec<Txid>) {
        let involves = |txid: &Txid| {
            let tx = &self.txs[txid];
            tx.output
                .iter()
                .any(|o| script_hash(&o.script_pubkey) == scripthash)
                || tx.input.iter().any(|i| {
                    self.prevout(&i.previous_output)
                        .is_some_and(|p| script_hash(&p.script_pubkey) == scripthash)
                })
        };
        let mempool = self
            .mempool
            .iter()
            .rev()
            .filter(|t| self.visible(t) && involves(t))
            .copied()
            .collect();
        let chain = self
            .blocks
            .iter()
            .rev()
            .flat_map(|b| b.txids.iter().rev())
            .filter(|t| self.visible(t) && involves(t))
            .copied()
            .collect();
        (mempool, chain)
    }

    fn spender(&self, outpoint: &OutPoint) -> Option<(Txid, usize)> {
        let mut candidates: Vec<&Txid> = self
            .blocks
            .iter()
            .flat_map(|b| b.txids.iter())
            .chain(self.mempool.iter())
            .collect();
        candidates.retain(|t| self.visible(t));
        candidates.into_iter().find_map(|txid| {
            self.txs[txid]
                .input
                .iter()
                .position(|i| i.previous_output == *outpoint)
                .map(|vin| (*txid, vin))
        })
    }

    fn outspend_json(&self, outpoint: &OutPoint) -> Json {
        match self.spender(outpoint) {
            Some((txid, vin)) => json!({
                "spent": true,
                "txid": txid.to_string(),
                "vin": vin,
                "status": self.status_json(&txid),
            }),
            None => json!({"spent": false}),
        }
    }

    fn broadcast(&mut self, body: &[u8]) -> Response {
        let Ok(raw) = hex::decode(String::from_utf8_lossy(body).trim()) else {
            return Response::text(400, "invalid hex");
        };
        let Ok(tx) = deserialize::<Transaction>(&raw) else {
            return Response::text(400, "TX decode failed");
        };
        let txid = tx.compute_txid();
        if self.txs.contains_key(&txid) {
            if self.confirmed_at.contains_key(&txid) {
                return Response::text(400, "Transaction outputs already in utxo set");
            }
            return Response::text(200, &txid.to_string());
        }
        for input in &tx.input {
            if self.prevout(&input.previous_output).is_none() {
                return Response::text(400, "bad-txns-inputs-missingorspent");
            }
            if self.spender(&input.previous_output).is_some() {
                return Response::text(400, "txn-mempool-conflict");
            }
        }
        self.txs.insert(txid, tx);
        self.mempool.push(txid);
        if self.withhold_broadcasts > 0 {
            self.withhold_broadcasts -= 1;
            self.withheld.insert(txid);
        }
        Response::text(200, &txid.to_string())
    }

    fn esplora(&mut self, method: &str, path: &str, body: &[u8]) -> Option<Response> {
        let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let txid_at = |i: usize| Txid::from_str(segments[i]).ok();
        Some(match (method, segments.as_slice()) {
            ("GET", ["block-height", height]) => {
                let height: u32 = height.parse().ok()?;
                match self.blocks.get(height as usize) {
                    Some(block) => Response::text(200, &block.hash.to_string()),
                    None => Response::text(404, "Block not found"),
                }
            }
            ("GET", ["blocks", "tip", "height"]) => Response::text(200, &self.tip().to_string()),
            ("GET", ["blocks", "tip", "hash"]) => {
                Response::text(200, &self.blocks[self.tip() as usize].hash.to_string())
            }
            ("GET", ["blocks"]) | ("GET", ["blocks", _]) => {
                let start = match segments.get(1) {
                    Some(h) => Ord::min(h.parse::<u32>().ok()?, self.tip()),
                    None => self.tip(),
                };
                let blocks: Vec<Json> = (0..=start)
                    .rev()
                    .take(10)
                    .map(|h| self.block_json(h))
                    .collect();
                Response::json(200, &Json::Array(blocks))
            }
            ("GET", ["scripthash", scripthash, "txs"]) => {
                let (mempool, chain) = self.history(scripthash);
                let txs: Vec<Json> = mempool
                    .iter()
                    .chain(chain.iter().take(PAGE))
                    .map(|t| self.tx_json(t))
                    .collect();
                Response::json(200, &Json::Array(txs))
            }
            ("GET", ["scripthash", scripthash, "txs", "chain", last]) => {
                let last = Txid::from_str(last).ok()?;
                let (_, chain) = self.history(scripthash);
                let txs: Vec<Json> = chain
                    .iter()
                    .skip_while(|t| **t != last)
                    .skip(1)
                    .take(PAGE)
                    .map(|t| self.tx_json(t))
                    .collect();
                Response::json(200, &Json::Array(txs))
            }
            ("GET", ["scripthash", scripthash, "txs", "mempool"]) => {
                let (mempool, _) = self.history(scripthash);
                let txs: Vec<Json> = mempool.iter().map(|t| self.tx_json(t)).collect();
                Response::json(200, &Json::Array(txs))
            }
            ("GET", ["tx", _]) => {
                let txid = txid_at(1)?;
                if self.visible(&txid) {
                    Response::json(200, &self.tx_json(&txid))
                } else {
                    Response::text(404, "Transaction not found")
                }
            }
            // Esplora answers "unconfirmed" for a TX it does not know, as for one in its mempool
            ("GET", ["tx", _, "status"]) => {
                let txid = txid_at(1)?;
                Response::json(200, &self.status_json(&txid))
            }
            ("GET", ["tx", _, "raw"]) => {
                let txid = txid_at(1)?;
                if self.visible(&txid) {
                    Response::bytes(200, serialize(&self.txs[&txid]))
                } else {
                    Response::text(404, "Transaction not found")
                }
            }
            ("GET", ["tx", _, "hex"]) => {
                let txid = txid_at(1)?;
                if self.visible(&txid) {
                    Response::text(200, &hex::encode(serialize(&self.txs[&txid])))
                } else {
                    Response::text(404, "Transaction not found")
                }
            }
            ("GET", ["tx", _, "outspends"]) => {
                let txid = txid_at(1)?;
                if !self.visible(&txid) {
                    return Some(Response::json(200, &json!([])));
                }
                let outspends: Vec<Json> = (0..self.txs[&txid].output.len())
                    .map(|vout| self.outspend_json(&OutPoint::new(txid, vout as u32)))
                    .collect();
                Response::json(200, &Json::Array(outspends))
            }
            ("GET", ["tx", _, "outspend", vout]) => {
                let txid = txid_at(1)?;
                let vout: u32 = vout.parse().ok()?;
                Response::json(200, &self.outspend_json(&OutPoint::new(txid, vout)))
            }
            ("POST", ["tx"]) => self.broadcast(body),
            ("GET", ["fee-estimates"]) => Response::json(
                200,
                &json!({"1": 2.0, "2": 2.0, "3": 2.0, "6": 1.0, "144": 1.0}),
            ),
            _ => return None,
        })
    }

    fn proxy(&mut self, content_type: &str, body: &[u8]) -> Response {
        let (method, params): (String, Json) = if content_type.starts_with("application/json") {
            let Ok(request) = serde_json::from_slice::<Json>(body) else {
                return Response::text(400, "invalid JSON");
            };
            (
                request["method"].as_str().unwrap_or_default().to_string(),
                request["params"].clone(),
            )
        } else {
            let fields = multipart_fields(content_type, body);
            (
                fields.get("method").cloned().unwrap_or_default(),
                fields
                    .get("params")
                    .and_then(|p| serde_json::from_str(p).ok())
                    .unwrap_or(Json::Null),
            )
        };
        self.proxy.methods.push(method.clone());
        if let Some(answer) = self
            .proxy
            .answers
            .iter_mut()
            .find(|(m, _, left)| *m == method && *left > 0)
        {
            answer.2 -= 1;
            return Response::json(200, &answer.1);
        }
        let ids = |key: &str| -> Vec<String> {
            params[key]
                .as_array()
                .map(|ids| {
                    ids.iter()
                        .filter_map(|id| id.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        let result = match method.as_str() {
            "server.info" => json!({
                "protocol_version": "1.0",
                "version": "0.4.0",
                "uptime": 1,
                "current_time": now().unix_timestamp().to_string(),
                "max_expiry_secs": "2592000",
                "max_quota": "100",
                "max_pow_difficulty": "0",
                "retention_grace_secs": "86400",
                "max_media": "21",
            }),
            // every invoice is reserved and open, and asks for no proof of work
            "invoice.check" => Json::Object(
                ids("invoice_ids")
                    .into_iter()
                    .map(|id| (id, json!({"status": "available", "pow_difficulty": "0"})))
                    .collect(),
            ),
            "invoice.prepare" | "media.post" | "ack.prepare" | "transfer.retrieved" => {
                json!(true)
            }
            "consignment.post" => {
                let transfer_id = params["transfer_id"].as_str().unwrap_or_default();
                let invoice_id = params["invoice_id"].as_str().unwrap_or_default();
                let consignment_hash = params["consignment_hash"].as_str().unwrap_or_default();
                self.proxy.posted.insert(
                    transfer_id.to_string(),
                    (invoice_id.to_string(), consignment_hash.to_string()),
                );
                json!(true)
            }
            "ack.get" => self.proxy.acks_of(&ids("transfer_ids")),
            // a TX a recipient ACKed has been released to it, and cannot be revoked any more
            "ack.clean" => {
                let released = self
                    .proxy
                    .acks_of(&ids("transfer_ids"))
                    .get("acks")
                    .and_then(|a| a.as_object())
                    .is_some_and(|a| a.values().any(|ack| ack == &json!(true)));
                if released {
                    return Response::json(
                        200,
                        &json!({"jsonrpc": "2.0", "id": null, "result": null,
                            "error": {"code": -107, "message": "TX already released"}}),
                    );
                }
                json!(true)
            }
            "ack.post" => json!({"result": true, "sender_pk": null, "signed_tx": null}),
            // no transfer was posted to the wallet's own invoices
            "transfer.list" => json!({}),
            _ => {
                self.unmatched.push(format!("proxy {method}"));
                return Response::text(404, "unknown method");
            }
        };
        Response::json(
            200,
            &json!({"jsonrpc": "2.0", "id": null, "result": result, "error": null}),
        )
    }

    /// ERA fork: a request to the scripted forwarder: refused as told, else relayed to the proxy
    /// when it is meant for it, with the headers rgb-lib sends.
    fn forward(&mut self, headers: &HashMap<String, String>, body: &[u8]) -> Response {
        let header = |name: &str| headers.get(name).cloned().unwrap_or_default();
        let content_type = header("content-type");
        let target = header(crate::api::forwarder::FORWARD_TARGET_HEADER);
        let kind = header(crate::api::forwarder::FORWARD_KIND_HEADER);
        let method = rpc_method(&content_type, body);
        self.forwarder
            .forwarded
            .push((target.clone(), kind.clone(), method.clone()));
        if let Some(refusal) = self
            .forwarder
            .refusals
            .iter_mut()
            .find(|(m, _, left)| *m == method && *left > 0)
        {
            refusal.2 -= 1;
            let mut response = Response::text(403, "refused");
            response.headers = vec![
                (
                    crate::api::forwarder::FORWARD_REFUSED_HEADER,
                    refusal.1.clone(),
                ),
                (
                    crate::api::forwarder::FORWARD_SESSION_HEADER,
                    FORWARDER_PATH.to_string(),
                ),
            ];
            return response;
        }
        let proxy = self.addr.map(|addr| format!("http://{addr}{PROXY_PATH}"));
        if kind != crate::api::forwarder::FORWARD_KIND_RGB_PROXY || Some(&target) != proxy.as_ref()
        {
            self.unmatched
                .push(format!("forward {kind} {target} {method}"));
            return Response::text(502, "no scripted target");
        }
        self.proxy(&content_type, body)
    }

    fn handle(
        &mut self,
        method: &str,
        path: &str,
        headers: &HashMap<String, String>,
        body: &[u8],
    ) -> Response {
        let content_type = headers.get("content-type").cloned().unwrap_or_default();
        let content_type = content_type.as_str();
        if path == FORWARDER_PATH && method == "POST" {
            return self.forward(headers, body);
        }
        if path == PROXY_PATH {
            self.forwarder.direct.push(rpc_method(content_type, body));
        }
        let line = format!("{method} {path}");
        if path != PROXY_PATH {
            self.log.push(line.clone());
        }
        let fault = self
            .faults
            .iter_mut()
            .find(|f| f.remaining > 0 && f.method == method && f.path == path)
            .map(|f| {
                f.remaining -= 1;
                (f.status, f.relay, f.body.clone())
            });
        if let Some((status, false, body)) = &fault {
            return Response::text(*status, body);
        }
        let response = if path == PROXY_PATH && method == "POST" {
            self.proxy(content_type, body)
        } else {
            match self.esplora(method, path, body) {
                Some(response) => response,
                None => {
                    self.unmatched.push(line);
                    Response::text(404, "no scripted route")
                }
            }
        };
        match fault {
            Some((status, true, body)) => Response::text(status, &body),
            _ => response,
        }
    }
}

/// The outputs paying each `(address, sats)`.
pub(crate) fn tx_outputs(outputs: &[(&str, u64)]) -> Vec<TxOut> {
    outputs
        .iter()
        .map(|(address, amount)| TxOut {
            value: Amount::from_sat(*amount),
            script_pubkey: BdkAddress::from_str(address)
                .unwrap()
                .assume_checked()
                .script_pubkey(),
        })
        .collect()
}

fn script_hash(script: &ScriptBuf) -> String {
    format!("{:x}", sha256::Hash::hash(script.as_bytes()))
}

/// The text fields of a `multipart/form-data` body (the file part is skipped).
fn multipart_fields(content_type: &str, body: &[u8]) -> HashMap<String, String> {
    let mut fields = HashMap::new();
    let Some(boundary) = content_type.split("boundary=").nth(1) else {
        return fields;
    };
    let delimiter = format!("--{}", boundary.trim_matches('"'));
    let body = String::from_utf8_lossy(body);
    for part in body.split(delimiter.as_str()) {
        let Some((headers, value)) = part.split_once("\r\n\r\n") else {
            continue;
        };
        let Some(name) = headers
            .split("name=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
        else {
            continue;
        };
        if headers.contains("filename=") {
            continue;
        }
        fields.insert(name.to_string(), value.trim_end_matches("\r\n").to_string());
    }
    fields
}

struct Response {
    status: u16,
    content_type: &'static str,
    // ERA fork: headers besides these (the forwarder's refusal)
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Response {
    fn text(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "text/plain",
            headers: vec![],
            body: body.as_bytes().to_vec(),
        }
    }

    fn json(status: u16, body: &Json) -> Self {
        Self {
            status,
            content_type: "application/json",
            headers: vec![],
            body: body.to_string().into_bytes(),
        }
    }

    fn bytes(status: u16, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type: "application/octet-stream",
            headers: vec![],
            body,
        }
    }
}

fn read_body(reader: &mut BufReader<TcpStream>, headers: &HashMap<String, String>) -> Vec<u8> {
    if headers
        .get("transfer-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"))
    {
        let mut body = vec![];
        loop {
            let mut size = String::new();
            if reader.read_line(&mut size).unwrap_or(0) == 0 {
                break;
            }
            let size = usize::from_str_radix(size.trim().split(';').next().unwrap_or("0"), 16)
                .unwrap_or(0);
            if size == 0 {
                let mut trailer = String::new();
                let _ = reader.read_line(&mut trailer);
                break;
            }
            let mut chunk = vec![0; size];
            if reader.read_exact(&mut chunk).is_err() {
                break;
            }
            body.extend(chunk);
            let mut crlf = [0; 2];
            let _ = reader.read_exact(&mut crlf);
        }
        body
    } else {
        let length = headers
            .get("content-length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let mut body = vec![0; length];
        let _ = reader.read_exact(&mut body);
        body
    }
}

fn serve(stream: TcpStream, state: Arc<Mutex<State>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_half);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return;
    };
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let body = read_body(&mut reader, &headers);
    let path = target.split('?').next().unwrap_or(target);
    let response = state.lock().unwrap().handle(method, path, &headers, &body);
    let mut stream = stream;
    let extra: String = response
        .headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    let head = format!(
        "HTTP/1.1 {} Scripted\r\nContent-Type: {}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
        response.status,
        response.content_type,
        response.body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&response.body);
    let _ = stream.flush();
}

/// A scripted chain and RGB proxy, served until dropped.
pub(crate) struct ScriptedChain {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

impl ScriptedChain {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(State {
            addr: Some(addr),
            ..State::new()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_state, thread_stop) = (state.clone(), stop.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                if thread_stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let state = thread_state.clone();
                thread::spawn(move || serve(stream, state));
            }
        });
        Self { addr, state, stop }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// The indexer URL.
    pub(crate) fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The RGB proxy as a transport endpoint (what an invoice carries).
    pub(crate) fn proxy_endpoint(&self) -> String {
        format!("rpc://{}{PROXY_PATH}", self.addr)
    }

    /// Pay `amount` sats to `address` from outside the wallet (in the mempool until mined).
    pub(crate) fn fund(&self, address: &str, amount: u64) -> Txid {
        self.pay(&[(address, amount)])
    }

    /// Pay each `(address, sats)` of `outputs` from outside the wallet in one transaction (in the
    /// mempool until mined), as a host funding several envelopes at once does.
    pub(crate) fn pay(&self, outputs: &[(&str, u64)]) -> Txid {
        let outputs = tx_outputs(outputs);
        let amount: u64 = outputs.iter().map(|o| o.value.to_sat()).sum();
        let mut state = self.state();
        state.funding_nonce += 1;
        let foreign = OutPoint::new(
            Txid::from_byte_array(
                sha256d::Hash::hash(&state.funding_nonce.to_le_bytes()).to_byte_array(),
            ),
            0,
        );
        state.foreign.insert(
            foreign,
            TxOut {
                value: Amount::from_sat(amount + 1000),
                script_pubkey: ScriptBuf::new_op_return([0u8; 4]),
            },
        );
        let tx = Transaction {
            version: Version::TWO,
            lock_time: LockTime::ZERO,
            input: vec![TxIn {
                previous_output: foreign,
                script_sig: ScriptBuf::new(),
                sequence: Sequence::MAX,
                witness: Witness::from_slice(&[[0u8; 64]]),
            }],
            output: outputs,
        };
        let txid = tx.compute_txid();
        state.txs.insert(txid, tx);
        state.mempool.push(txid);
        txid
    }

    /// Replace `txid`, which the indexer has in its mempool, by a transaction spending the same
    /// coins and paying `outputs` instead: a fee bump, or another wallet on the same seed spending
    /// those coins (full RBF). The replaced transaction leaves every mempool, as an evicted one
    /// does, and can be [readmitted](Self::readmit).
    pub(crate) fn replace(&self, txid: &str, outputs: &[(&str, u64)]) -> Txid {
        let replaced = Txid::from_str(txid).unwrap();
        let mut state = self.state();
        assert!(
            !state.confirmed_at.contains_key(&replaced),
            "a mined TX cannot be replaced"
        );
        assert!(state.mempool.contains(&replaced), "not in the mempool");
        let replacement = Transaction {
            output: tx_outputs(outputs),
            ..state.txs[&replaced].clone()
        };
        Self::replace_in(&mut state, replaced, replacement)
    }

    /// [`Self::replace`] by a signed transaction, for one spending coins of the wallet: BDK drops
    /// an unconfirmed transaction whose signature of a coin it owns does not verify.
    pub(crate) fn replace_with(&self, txid: &str, replacement: Transaction) -> Txid {
        let replaced = Txid::from_str(txid).unwrap();
        let mut state = self.state();
        assert!(state.mempool.contains(&replaced), "not in the mempool");
        let spent = |tx: &Transaction| -> Vec<OutPoint> {
            tx.input.iter().map(|i| i.previous_output).collect()
        };
        assert_eq!(spent(&replacement), spent(&state.txs[&replaced]));
        Self::replace_in(&mut state, replaced, replacement)
    }

    fn replace_in(state: &mut State, replaced: Txid, replacement: Transaction) -> Txid {
        let original = state.txs.remove(&replaced).unwrap();
        let txid = replacement.compute_txid();
        assert_ne!(txid, replaced, "a replacement pays something else");
        state.mempool.retain(|t| *t != replaced);
        state.evicted.insert(replaced, original);
        state.txs.insert(txid, replacement);
        state.mempool.push(txid);
        txid
    }

    /// Broadcast again a transaction that left every mempool (evicted or replaced), as whoever
    /// kept it can: back in the mempool, once no transaction the indexer knows spends its coins.
    pub(crate) fn readmit(&self, txid: &str) {
        let txid = Txid::from_str(txid).unwrap();
        let mut state = self.state();
        let tx = state
            .evicted
            .remove(&txid)
            .expect("a TX that left the mempool");
        for input in &tx.input {
            assert!(
                state.spender(&input.previous_output).is_none(),
                "a TX the indexer knows spends its coins: evict it first"
            );
        }
        state.txs.insert(txid, tx);
        state.mempool.push(txid);
    }

    /// Mine `count` blocks, the first with every transaction the indexer knows in its mempool.
    pub(crate) fn mine(&self, count: u32) {
        let mut state = self.state();
        for _ in 0..count {
            let height = state.blocks.len() as u32;
            let (mined, kept): (Vec<Txid>, Vec<Txid>) = std::mem::take(&mut state.mempool)
                .into_iter()
                .partition(|t| !state.withheld.contains(t));
            state.mempool = kept;
            for txid in &mined {
                state.confirmed_at.insert(*txid, height);
            }
            let previous = state.blocks.last().unwrap();
            let hash = BlockHash::from_byte_array(
                sha256d::Hash::hash(&[previous.hash.as_byte_array(), &b"scripted"[..]].concat())
                    .to_byte_array(),
            );
            let time = previous.time + BLOCK_INTERVAL;
            state.blocks.push(Block {
                hash,
                time,
                txids: mined,
            });
        }
    }

    /// The chain as JSON: the transactions of every block by height, the ones in the mempool, and
    /// the outputs the chain never saw created. [`Self::load`] reads it back, on any rev: the
    /// hash and time of a block depend on its height alone.
    pub(crate) fn dump(&self) -> Json {
        let state = self.state();
        let hex_of = |txids: &[Txid]| -> Vec<String> {
            txids
                .iter()
                .map(|t| hex::encode(serialize(&state.txs[t])))
                .collect()
        };
        let blocks: Vec<Vec<String>> = state.blocks.iter().map(|b| hex_of(&b.txids)).collect();
        let mut foreign: Vec<(String, u64, String)> = state
            .foreign
            .iter()
            .map(|(o, t)| {
                (
                    o.to_string(),
                    t.value.to_sat(),
                    t.script_pubkey.to_hex_string(),
                )
            })
            .collect();
        foreign.sort();
        json!({"blocks": blocks, "mempool": hex_of(&state.mempool), "foreign": foreign})
    }

    /// A chain [`Self::dump`] wrote, on this rev or an older one.
    pub(crate) fn load(dump: &str) -> Self {
        let dump: Json = serde_json::from_str(dump).unwrap();
        let chain = Self::start();
        let txs = |list: &Json| -> Vec<Transaction> {
            list.as_array()
                .unwrap()
                .iter()
                .map(|tx| {
                    bdk_wallet::bitcoin::consensus::encode::deserialize_hex(tx.as_str().unwrap())
                        .unwrap()
                })
                .collect()
        };
        for output in dump["foreign"].as_array().unwrap() {
            chain.state().foreign.insert(
                OutPoint::from_str(output[0].as_str().unwrap()).unwrap(),
                TxOut {
                    value: Amount::from_sat(output[1].as_u64().unwrap()),
                    script_pubkey: ScriptBuf::from_hex(output[2].as_str().unwrap()).unwrap(),
                },
            );
        }
        let admit = |list: &Json| {
            for tx in txs(list) {
                let txid = tx.compute_txid();
                let mut state = chain.state();
                state.txs.insert(txid, tx);
                state.mempool.push(txid);
            }
        };
        for block in &dump["blocks"].as_array().unwrap()[1..] {
            admit(block);
            chain.mine(1);
        }
        admit(&dump["mempool"]);
        chain
    }

    /// Whether the indexer knows `txid` (in its mempool or in a block).
    pub(crate) fn knows(&self, txid: &str) -> bool {
        self.state().visible(&Txid::from_str(txid).unwrap())
    }

    /// Whether `txid` is in a block.
    pub(crate) fn is_confirmed(&self, txid: &str) -> bool {
        self.state()
            .confirmed_at
            .contains_key(&Txid::from_str(txid).unwrap())
    }

    /// The next `count` broadcasts are accepted but never reach the indexer.
    pub(crate) fn withhold_broadcasts(&self, count: usize) {
        self.state().withhold_broadcasts = count;
    }

    /// The indexer starts knowing a withheld transaction (its mempool).
    pub(crate) fn release(&self, txid: &str) {
        self.state().withheld.remove(&Txid::from_str(txid).unwrap());
    }

    /// ERA fork (D63): someone else broadcasts `tx`, e.g. the recipient a sender proxy released
    /// it to. Panics if the indexer refuses it.
    pub(crate) fn publish(&self, tx: &Transaction) {
        let response = self
            .state()
            .broadcast(hex::encode(serialize(tx)).as_bytes());
        assert_eq!(response.status, 200, "the indexer refused the TX");
    }

    /// A transaction in the mempool leaves every mempool.
    pub(crate) fn evict(&self, txid: &str) {
        let txid = Txid::from_str(txid).unwrap();
        let mut state = self.state();
        assert!(
            !state.confirmed_at.contains_key(&txid),
            "a mined TX cannot be evicted"
        );
        state.mempool.retain(|t| *t != txid);
        if let Some(tx) = state.txs.remove(&txid) {
            state.evicted.insert(txid, tx);
        }
    }

    /// Answer the next `times` requests `method path` with `status`; with `relay`, after the
    /// request took effect.
    pub(crate) fn fault(&self, method: &str, path: &str, status: u16, relay: bool, times: usize) {
        self.fault_answering(method, path, status, relay, times, "scripted fault");
    }

    /// [`Self::fault`] with the body of the answer (an error page that names what it was asked).
    pub(crate) fn fault_answering(
        &self,
        method: &str,
        path: &str,
        status: u16,
        relay: bool,
        times: usize,
        body: &str,
    ) {
        self.state().faults.push(Fault {
            method: method.to_string(),
            path: path.to_string(),
            status,
            relay,
            remaining: times,
            body: body.to_string(),
        });
    }

    /// A recipient the test holds the key of: the proxy signs the ACKs set for it with that key.
    /// Returns the public key to put in the recipient (the invoice's `pk`).
    pub(crate) fn recipient_key(&self, recipient_id: &str) -> String {
        let sk = crate::encryption::gen_ed25519();
        let pk = hex::encode(sk.verifying_key().to_bytes());
        self.state()
            .proxy
            .recipient_keys
            .insert(recipient_id.to_string(), sk);
        pk
    }

    /// ERA fork: the RGB proxy answers the next `times` requests of `method` with `response`, a
    /// whole JSON-RPC answer (an error of the proxy's own, or neither a result nor an error),
    /// instead of serving them. The requests count among [`Self::proxy_methods`].
    pub(crate) fn answer(&self, method: &str, response: Json, times: usize) {
        self.state()
            .proxy
            .answers
            .push((method.to_string(), response, times));
    }

    /// The RGB proxy's ACK (or NACK) for a recipient.
    pub(crate) fn set_ack(&self, recipient_id: &str, ack: bool) {
        self.state()
            .proxy
            .acks
            .insert(recipient_id.to_string(), ack);
    }

    /// The requests the indexer received, as `METHOD /path` (the proxy's are not among them).
    pub(crate) fn requests(&self) -> Vec<String> {
        self.state().log.clone()
    }

    /// Forget the requests received so far.
    pub(crate) fn clear_requests(&self) {
        self.state().log.clear();
    }

    /// The JSON-RPC methods the RGB proxy received.
    pub(crate) fn proxy_methods(&self) -> Vec<String> {
        self.state().proxy.methods.clone()
    }

    /// ERA fork: the scripted forwarder's URL (`OnlineOptions::forwarder_url`).
    pub(crate) fn forwarder_url(&self) -> String {
        format!("http://{}{FORWARDER_PATH}", self.addr)
    }

    /// ERA fork: (target, kind, method) of every request the forwarder was given.
    pub(crate) fn forwarded(&self) -> Vec<(String, String, String)> {
        self.state().forwarder.forwarded.clone()
    }

    /// ERA fork: the methods of the proxy requests that reached the proxy without the forwarder.
    pub(crate) fn direct_proxy_methods(&self) -> Vec<String> {
        self.state().forwarder.direct.clone()
    }

    /// ERA fork: the forwarder refuses the next `times` requests of `method` with `reason`.
    pub(crate) fn refuse(&self, method: &str, reason: &str, times: usize) {
        self.state()
            .forwarder
            .refusals
            .push((method.to_string(), reason.to_string(), times));
    }

    pub(crate) fn assert_all_matched(&self) {
        let unmatched = self.state().unmatched.clone();
        assert!(
            unmatched.is_empty(),
            "requests no scripted route answers: {unmatched:?}"
        );
    }
}

impl Drop for ScriptedChain {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // wake the accept loop so that it sees the flag
        let _ = TcpStream::connect(self.addr);
        if !thread::panicking() {
            self.assert_all_matched();
        }
    }
}

// Wallets on the scripted chain: an issuer of an NIA asset and its sends, as the fork's tests of
// CC-99 and the self-tests below use them

pub(crate) const FUNDING: u64 = 100_000_000;
pub(crate) const WITNESS_SATS: u64 = 1000;
pub(crate) const UTXOS: u8 = 4;
pub(crate) const UTXO_SATS: u32 = 100_000;

/// A funded wallet with colored UTXOs and an issued NIA asset, online on `chain`.
pub(crate) struct Issuer {
    pub(crate) wallet: Wallet,
    pub(crate) online: Online,
    pub(crate) asset_id: String,
}

pub(crate) fn online_options(chain: &ScriptedChain) -> OnlineOptions {
    OnlineOptions {
        indexer_config: IndexerConfig::Esplora { url: chain.url() },
        skip_consistency_check: false,
        vanilla_sync_lookback: INDEXER_SYNC_LOOKBACK as u32,
        failed_witness_receive_grace_secs: FAILED_WITNESS_RECEIVE_GRACE_SECS,
        proxy_auth_keys: HashMap::new(),
        evm_chains: HashMap::new(),
        forwarder_url: None,
        complete_unrecorded_spends: false,
        defer_unavailable_evm_chains: false,
    }
}

/// A funded wallet with `utxos` colored UTXOs, online on `chain`.
pub(crate) fn funded(chain: &ScriptedChain, utxos: u8) -> (Wallet, Online) {
    let mut wallet = get_test_wallet(true, None);
    let online = wallet.go_online(online_options(chain)).unwrap();
    chain.fund(&wallet.get_address().unwrap(), FUNDING);
    chain.mine(1);
    wallet
        .create_utxos(online, false, Some(utxos), Some(UTXO_SATS), FEE_RATE, false)
        .unwrap();
    chain.mine(1);
    (wallet, online)
}

/// A new NIA asset, one allocation of each amount.
pub(crate) fn issue(wallet: &Wallet, amounts: Vec<u64>) -> String {
    wallet
        .issue_asset_nia(TICKER.to_string(), NAME.to_string(), PRECISION, amounts)
        .unwrap()
        .asset_id
}

pub(crate) fn issuer(chain: &ScriptedChain, amounts: Vec<u64>) -> Issuer {
    let (wallet, online) = funded(chain, UTXOS);
    let asset_id = issue(&wallet, amounts);
    Issuer {
        wallet,
        online,
        asset_id,
    }
}

/// A witness recipient on an address of a fresh wallet.
pub(crate) fn witness_recipient(chain: &ScriptedChain, amount: u64) -> Recipient {
    let mut other = get_test_wallet(false, None);
    let script = BdkAddress::from_str(&other.get_address().unwrap())
        .unwrap()
        .assume_checked()
        .script_pubkey();
    let recipient_id = recipient_id_from_script_buf(script, BitcoinNetwork::Regtest);
    let public_key = chain.recipient_key(&recipient_id);
    Recipient {
        recipient_id,
        witness_data: Some(WitnessData {
            amount_sat: WITNESS_SATS,
            blinding: None,
        }),
        assignment: Assignment::Fungible(amount),
        transport_endpoints: vec![chain.proxy_endpoint()],
        public_key: Some(public_key),
        encryption: Encryption::Unsupported,
        // the operation's expiration (DURATION_SEND_TRANSFER) has to leave time before it
        expiration_timestamp: Some(
            (now().unix_timestamp() + 2 * DURATION_SEND_TRANSFER as i64) as u64,
        ),
    }
}

/// `send_begin` of `amount` of the issued asset to a fresh witness recipient, signed.
pub(crate) fn begin_send(
    chain: &ScriptedChain,
    party: &mut Issuer,
    amount: u64,
    donation: bool,
) -> (SendBeginResult, String, Recipient) {
    let recipient = witness_recipient(chain, amount);
    let begin = party
        .wallet
        .send_begin(
            party.online,
            HashMap::from([(party.asset_id.clone(), vec![recipient.clone()])]),
            donation,
            FEE_RATE,
            MIN_CONFIRMATIONS,
            (now().unix_timestamp() + DURATION_SEND_TRANSFER as i64) as u64,
            Some(chain.proxy_endpoint()),
            false,
        )
        .unwrap();
    let signed = party.wallet.sign_psbt(begin.psbt.clone(), None).unwrap();
    (begin, signed, recipient)
}

pub(crate) fn psbt_txid(psbt: &str) -> String {
    Psbt::from_str(psbt)
        .unwrap()
        .unsigned_tx
        .compute_txid()
        .to_string()
}

pub(crate) fn status_of(wallet: &Wallet, batch_transfer_idx: i32) -> TransferStatus {
    wallet
        .list_transfers(AssetFilter::AnyOrNone, TransferScope::All)
        .unwrap()
        .into_iter()
        .find(|t| t.batch_transfer_idx == batch_transfer_idx)
        .unwrap()
        .status
}

pub(crate) fn spendable(wallet: &Wallet, asset_id: &str) -> u64 {
    wallet
        .get_asset_balance(asset_id.to_string())
        .unwrap()
        .spendable
}

mod tests {
    use super::*;

    #[test]
    #[parallel]
    fn carries_a_donation_to_settled() {
        let chain = ScriptedChain::start();
        let mut party = issuer(&chain, vec![AMOUNT]);
        assert_eq!(spendable(&party.wallet, &party.asset_id), AMOUNT);

        let (begin, signed, _) = begin_send(&chain, &mut party, AMOUNT_SMALL, true);
        let idx = begin.batch_transfer_idx.unwrap();
        let result = party.wallet.send_end(party.online, signed).unwrap();
        assert!(chain.knows(&result.txid));
        assert_eq!(
            status_of(&party.wallet, idx),
            TransferStatus::WaitingConfirmations
        );
        assert!(chain.proxy_methods().contains(&s!("consignment.post")));

        chain.mine(1);
        party
            .wallet
            .refresh(party.online, None, vec![], false)
            .unwrap();
        assert_eq!(status_of(&party.wallet, idx), TransferStatus::Settled);
        assert_eq!(
            spendable(&party.wallet, &party.asset_id),
            AMOUNT - AMOUNT_SMALL
        );

        // the change is spendable again: a second send from it goes through
        let (_, signed, _) = begin_send(&chain, &mut party, AMOUNT_SMALL, true);
        let result = party.wallet.send_end(party.online, signed).unwrap();
        assert!(chain.knows(&result.txid));
        chain.assert_all_matched();
    }

    #[test]
    #[parallel]
    fn broadcasts_a_send_once_its_recipient_acks() {
        let chain = ScriptedChain::start();
        let mut party = issuer(&chain, vec![AMOUNT]);
        let (begin, signed, recipient) = begin_send(&chain, &mut party, AMOUNT_SMALL, false);
        let idx = begin.batch_transfer_idx.unwrap();
        let txid = psbt_txid(&signed);
        party.wallet.send_end(party.online, signed).unwrap();
        assert_eq!(
            status_of(&party.wallet, idx),
            TransferStatus::WaitingCounterparty
        );
        assert!(!chain.knows(&txid));

        // no ACK yet: refresh asks and waits
        party
            .wallet
            .refresh(party.online, None, vec![], false)
            .unwrap();
        assert_eq!(
            status_of(&party.wallet, idx),
            TransferStatus::WaitingCounterparty
        );
        assert!(chain.proxy_methods().contains(&s!("ack.get")));

        chain.set_ack(&recipient.recipient_id, true);
        party
            .wallet
            .refresh(party.online, None, vec![], false)
            .unwrap();
        assert_eq!(
            status_of(&party.wallet, idx),
            TransferStatus::WaitingConfirmations
        );
        assert!(chain.knows(&txid));
        chain.mine(1);
        assert!(chain.is_confirmed(&txid));
        party
            .wallet
            .refresh(party.online, None, vec![], false)
            .unwrap();
        assert_eq!(status_of(&party.wallet, idx), TransferStatus::Settled);
    }

    // CC-99 S1, as upstream rgb-lib meets it: the broadcast reaches the network, its answer and the
    // lookup that follows are lost, send_end rolls back, and the next go_online refuses the wallet.
    // ERA fork (D63): without the completion, the check lets the spend of the donation's own TX
    // through instead, and the donation stays Initiated
    #[test]
    #[parallel]
    fn loses_a_relayed_broadcast_answer() {
        let chain = ScriptedChain::start();
        let mut party = issuer(&chain, vec![AMOUNT]);
        let (begin, signed, _) = begin_send(&chain, &mut party, AMOUNT_SMALL, true);
        let idx = begin.batch_transfer_idx.unwrap();
        let txid = psbt_txid(&signed);
        chain.fault("POST", "/tx", 502, true, 1);
        chain.fault("GET", &format!("/tx/{txid}/status"), 502, false, 1);
        chain.clear_requests();

        let result = party.wallet.send_end(party.online, signed);
        assert_matches!(result, Err(Error::Indexer { .. }));
        assert_eq!(
            chain.requests(),
            vec![s!("POST /tx"), format!("GET /tx/{txid}/status")]
        );
        assert!(chain.knows(&txid));
        assert_eq!(status_of(&party.wallet, idx), TransferStatus::Initiated);

        party.wallet.go_offline();
        party.online = party.wallet.go_online(online_options(&chain)).unwrap();
        assert_eq!(status_of(&party.wallet, idx), TransferStatus::Initiated);
    }

    #[test]
    #[parallel]
    fn withholds_releases_and_evicts() {
        let chain = ScriptedChain::start();
        let mut party = issuer(&chain, vec![AMOUNT]);

        // a broadcast that never reaches the indexer, until released
        let (_, signed, _) = begin_send(&chain, &mut party, AMOUNT_SMALL, true);
        let withheld = psbt_txid(&signed);
        chain.withhold_broadcasts(1);
        party.wallet.send_end(party.online, signed).unwrap();
        assert!(!chain.knows(&withheld));
        chain.mine(1);
        assert!(!chain.is_confirmed(&withheld));
        chain.release(&withheld);
        assert!(chain.knows(&withheld));
        chain.mine(1);
        assert!(chain.is_confirmed(&withheld));

        // a TX that leaves every mempool
        party
            .wallet
            .refresh(party.online, None, vec![], false)
            .unwrap();
        let (_, signed, _) = begin_send(&chain, &mut party, AMOUNT_SMALL, true);
        let evicted = psbt_txid(&signed);
        party.wallet.send_end(party.online, signed).unwrap();
        assert!(chain.knows(&evicted));
        chain.evict(&evicted);
        assert!(!chain.knows(&evicted));
    }
}
