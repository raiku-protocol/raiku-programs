import "dotenv/config";
import * as anchor from "@coral-xyz/anchor";
import { Connection, Keypair } from "@solana/web3.js";
import BN from "bn.js";
import { readFileSync } from "fs";
import { resolve } from "path";

function usage(): never {
  console.error(`Usage: npx tsx scripts/init-programs.ts \\
  --authority <pubkey> \\
  --expired-funds-account <pubkey> \\
  --num-epochs-valid <number> \\
  --max-validator-commission-bps <number>

Required environment variables:
  RAIKU_DEPLOY_PAYER      - JSON array of the deploy payer keypair
  RAIKU_RPC_URL           - RPC URL for the target cluster

Optional environment variables:
  RAIKU_WS_URL            - WebSocket URL (if different from RPC URL)`);
  process.exit(1);
}

function parseArgs(): {
  authority: anchor.web3.PublicKey;
  expiredFundsAccount: anchor.web3.PublicKey;
  numEpochsValid: number;
  maxValidatorCommissionBps: number;
} {
  const args = process.argv.slice(2);
  let authority: string | undefined;
  let expiredFundsAccount: string | undefined;
  let numEpochsValid: string | undefined;
  let maxValidatorCommissionBps: string | undefined;

  for (let i = 0; i < args.length; i++) {
    switch (args[i]) {
      case "--authority":
        authority = args[++i];
        break;
      case "--expired-funds-account":
        expiredFundsAccount = args[++i];
        break;
      case "--num-epochs-valid":
        numEpochsValid = args[++i];
        break;
      case "--max-validator-commission-bps":
        maxValidatorCommissionBps = args[++i];
        break;
      default:
        console.error(`Unknown argument: ${args[i]}`);
        usage();
    }
  }

  if (
    !authority ||
    !expiredFundsAccount ||
    !numEpochsValid ||
    !maxValidatorCommissionBps
  ) {
    console.error("Error: All arguments are required.\n");
    usage();
  }

  const parsedNumEpochs = parseInt(numEpochsValid, 10);
  const parsedCommissionBps = parseInt(maxValidatorCommissionBps, 10);

  if (isNaN(parsedNumEpochs) || parsedNumEpochs <= 0) {
    console.error("Error: --num-epochs-valid must be a positive integer.\n");
    usage();
  }

  if (isNaN(parsedCommissionBps) || parsedCommissionBps < 0) {
    console.error(
      "Error: --max-validator-commission-bps must be a non-negative integer.\n"
    );
    usage();
  }

  return {
    authority: new anchor.web3.PublicKey(authority),
    expiredFundsAccount: new anchor.web3.PublicKey(expiredFundsAccount),
    numEpochsValid: new BN(parsedNumEpochs),
    maxValidatorCommissionBps: parsedCommissionBps,
  };
}

function loadIdl(name: string): anchor.Idl {
  const idlPath = resolve(`./target/idl/${name}.json`);
  return JSON.parse(readFileSync(idlPath, "utf-8"));
}

async function isAlreadyInitialized(
  connection: Connection,
  programId: anchor.web3.PublicKey,
  seed: string
): Promise<boolean> {
  const [configPda] = anchor.web3.PublicKey.findProgramAddressSync(
    [Buffer.from(seed)],
    programId
  );
  const account = await connection.getAccountInfo(configPda);
  return account !== null;
}

async function main() {
  // Validate env vars
  const payerJson = process.env.RAIKU_DEPLOY_PAYER;
  if (!payerJson) {
    console.error("Error: RAIKU_DEPLOY_PAYER environment variable is not set");
    process.exit(1);
  }

  const rpcUrl = process.env.RAIKU_RPC_URL;
  if (!rpcUrl) {
    console.error("Error: RAIKU_RPC_URL environment variable is not set");
    process.exit(1);
  }

  const params = parseArgs();

  // Setup provider
  const payer = Keypair.fromSecretKey(Uint8Array.from(JSON.parse(payerJson)));
  const wsUrl = process.env.RAIKU_WS_URL;
  const connection = new Connection(rpcUrl, {
    commitment: "confirmed",
    confirmTransactionInitialTimeout: 120000,
    ...(wsUrl && { wsEndpoint: wsUrl }),
  });
  const wallet = new anchor.Wallet(payer);
  const provider = new anchor.AnchorProvider(connection, wallet, {
    commitment: "confirmed",
    preflightCommitment: "confirmed",
  });

  // Initialize tip-payment
  const tipPaymentIdl = loadIdl("tip_payment");
  const tipPaymentProgram = new anchor.Program(tipPaymentIdl, provider);
  let tipPaymentSkipped = false;

  if (
    await isAlreadyInitialized(
      connection,
      tipPaymentProgram.programId,
      "CONFIG_ACCOUNT"
    )
  ) {
    console.log("tip-payment already initialized, skipping.");
    tipPaymentSkipped = true;
  } else {
    console.log("Initializing tip-payment program...");
    const txTipPayment = await tipPaymentProgram.methods.initialize().rpc();
    console.log(`tip-payment initialized. tx: ${txTipPayment}`);
  }

  // Initialize tip-distribution
  const tipDistributionIdl = loadIdl("tip_distribution");
  const tipDistributionProgram = new anchor.Program(
    tipDistributionIdl,
    provider
  );
  let tipDistributionSkipped = false;

  if (
    await isAlreadyInitialized(
      connection,
      tipDistributionProgram.programId,
      "CONFIG_ACCOUNT"
    )
  ) {
    console.log("tip-distribution already initialized, skipping.");
    tipDistributionSkipped = true;
  } else {
    console.log("Initializing tip-distribution program...");
    const txTipDistribution = await tipDistributionProgram.methods
      .initialize(
        params.authority,
        params.expiredFundsAccount,
        params.numEpochsValid,
        params.maxValidatorCommissionBps
      )
      .rpc();
    console.log(`tip-distribution initialized. tx: ${txTipDistribution}`);
  }

  if (tipPaymentSkipped && tipDistributionSkipped) {
    console.log("\nBoth programs already initialized.");
  } else {
    console.log("\nBoth programs initialized successfully!");
  }
}

main().catch((err) => {
  console.error("Initialization failed:", err);
  process.exit(1);
});
