import "dotenv/config";
import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { EscrowContract } from "../target/types/escrow_contract";
import { assert } from "chai";
import * as ed from "@noble/ed25519";
import {
  Ed25519Program,
  SYSVAR_INSTRUCTIONS_PUBKEY,
} from "@solana/web3.js";

// Must match WITHDRAWAL_COOLDOWN_PERIOD in the Rust contract
// AUCTION_DURATION (100) + LOOKAHEAD_SLOTS (150) + CLOSURE_DETECTION_BUFFER (50)
const CLOSING_PERIOD = 300;

describe("escrow contract", () => {
  anchor.setProvider(anchor.AnchorProvider.env());

  const program = anchor.workspace.escrowContract as Program<EscrowContract>;
  const provider = anchor.AnchorProvider.env();

  let user: anchor.web3.PublicKey;
  let userVault: anchor.web3.PublicKey;

  before(async () => {
    user = provider.wallet.publicKey;
    [userVault] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from("user-vault"), user.toBuffer()],
      program.programId
    );
  });

  async function waitForSlot(targetSlot: number): Promise<void> {
    let currentSlot = await provider.connection.getSlot();
    while (currentSlot < targetSlot) {
      await new Promise((resolve) => setTimeout(resolve, 400));
      currentSlot = await provider.connection.getSlot();
    }
  }

  function loadMarketplaceServiceKeypair(): anchor.web3.Keypair {
    const keypairJson = process.env.RAIKU_MARKETPLACE_SERVICE_KEYPAIR;
    if (!keypairJson) {
      throw new Error(
        "RAIKU_MARKETPLACE_SERVICE_KEYPAIR environment variable not set"
      );
    }
    return anchor.web3.Keypair.fromSecretKey(
      new Uint8Array(JSON.parse(keypairJson))
    );
  }

  function loadTreasuryKeypairs(): anchor.web3.Keypair[] {
    const treasuryKeypairsJson = process.env.RAIKU_TREASURY_KEYPAIRS;
    if (!treasuryKeypairsJson) {
      throw new Error("RAIKU_TREASURY_KEYPAIRS environment variable not set");
    }
    const keypairs = JSON.parse(treasuryKeypairsJson);
    if (!Array.isArray(keypairs) || keypairs.length !== 1) {
      throw new Error(
        "RAIKU_TREASURY_KEYPAIRS must be an array of 1 keypair array"
      );
    }
    return keypairs.map((kp: number[]) =>
      anchor.web3.Keypair.fromSecretKey(new Uint8Array(kp))
    );
  }

  describe("deposit", () => {
    it("Deposits SOL into escrow successfully", async () => {
      const depositAmount = 500 * anchor.web3.LAMPORTS_PER_SOL; // 500 tokens

      let userInitialSol = await provider.connection.getBalance(user);
      assert.isAbove(userInitialSol, depositAmount);

      // Make the deposit
      await program.methods.deposit(new anchor.BN(depositAmount)).rpc();

      const vaultAccount = await program.account.userVault.fetch(userVault);
      assert.equal(
        vaultAccount.owner.toString(),
        user.toString(),
        "Vault owner should match user"
      );

      // Fetch final balances and calculate rent exemption
      const userFinalSol = await provider.connection.getBalance(user);
      const vaultFinalSol = await provider.connection.getBalance(
        userVault
      );
      const vaultAccountInfo = await provider.connection.getAccountInfo(
        userVault
      );
      const vaultRentExemption =
        await provider.connection.getMinimumBalanceForRentExemption(
          vaultAccountInfo.space
        );
      const fee = 5000; // determined from running it once

      // Check that the user's balance has decreased and the vault's balance has increased.
      assert.equal(
        userFinalSol,
        userInitialSol - depositAmount - vaultRentExemption - fee,
        "User token balance should be reduced"
      );

      assert.equal(
        vaultFinalSol,
        depositAmount + vaultRentExemption,
        "Vault token balance should match deposit amount"
      );
    });
  });

  describe("settle_payment", () => {
    let treasuryAccounts: anchor.web3.PublicKey[];
    let marketplaceServiceKeypair: anchor.web3.Keypair;

    before(async () => {
      marketplaceServiceKeypair = loadMarketplaceServiceKeypair();
      treasuryAccounts = loadTreasuryKeypairs().map((kp) => kp.publicKey);

      // Airdrop SOL to marketplace service for transaction fees
      const airdropSig = await provider.connection.requestAirdrop(
        marketplaceServiceKeypair.publicKey,
        2 * anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(airdropSig);

      // Initialize vault with a deposit from the user
      const depositAmount = new anchor.BN(5000 * 10 ** 9);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Successfully settles payment to treasury", async () => {
      const settleAmount = 1_000 * anchor.web3.LAMPORTS_PER_SOL;

      // Record the initial balances
      const vaultInitialSol = await provider.connection.getBalance(userVault);
      const treasuryInitialSol = await provider.connection.getBalance(
        treasuryAccounts[0]
      );

      // Execute the settle_payment instruction
      await program.methods
        .settlePayment(user, new anchor.BN(settleAmount))
        .accounts({
          marketplaceAuthority: marketplaceServiceKeypair.publicKey,
          treasuryAccount: treasuryAccounts[0],
        })
        .signers([marketplaceServiceKeypair])
        .rpc();

      // Record the final balances
      const vaultFinalSol = await provider.connection.getBalance(userVault);
      const treasuryFinalSol = await provider.connection.getBalance(
        treasuryAccounts[0]
      );

      // Assertions
      assert.equal(
        vaultFinalSol,
        vaultInitialSol - settleAmount,
        "Vault deposited_amount should be reduced"
      );

      assert.equal(
        treasuryFinalSol,
        treasuryInitialSol + settleAmount,
        "Treasury token balance should increase"
      );
    });

    it("Fails when called by unauthorized account", async () => {
      const unauthorizedKeypair = anchor.web3.Keypair.generate();

      const airdropSig = await provider.connection.requestAirdrop(
        unauthorizedKeypair.publicKey,
        anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(airdropSig);

      const settleAmount = 100 * anchor.web3.LAMPORTS_PER_SOL;

      try {
        await program.methods
          .settlePayment(user, new anchor.BN(settleAmount))
          .accounts({
            marketplaceAuthority: unauthorizedKeypair.publicKey,
            treasuryAccount: treasuryAccounts[0],
          })
          .signers([unauthorizedKeypair])
          .rpc();
        assert.fail("Should have failed with unauthorized error");
      } catch (err) {
        assert.include(
          err.message,
          "UnauthorizedMarketplace",
          "Should fail with UnauthorizedMarketplace error"
        );
      }
    });

    it("Fails with insufficient balance", async () => {
      const vaultBalance = await provider.connection.getBalance(userVault);
      const excessiveAmount =
        vaultBalance + 1000 * anchor.web3.LAMPORTS_PER_SOL;

      try {
        await program.methods
          .settlePayment(user, new anchor.BN(excessiveAmount))
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            treasuryAccount: treasuryAccounts[0],
          })
          .signers([marketplaceServiceKeypair])
          .rpc();
        assert.fail("Should have failed with insufficient balance error");
      } catch (err) {
        assert.include(
          err.message,
          "InsufficientBalance",
          "Should fail with InsufficientBalance error"
        );
      }
    });

    it("Fails with zero amount", async () => {
      const zeroAmount = new anchor.BN(0);

      try {
        await program.methods
          .settlePayment(user, zeroAmount)
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            treasuryAccount: treasuryAccounts[0],
          })
          .signers([marketplaceServiceKeypair])
          .rpc();
        assert.fail("Should have failed with ZeroSettlement error");
      } catch (err) {
        assert.include(
          err.message,
          "ZeroSettlement",
          "Should fail with ZeroSettlement error"
        );
      }
    });
  });

  describe("initiate_closure", () => {

    beforeEach(async () => {
      // Deposit to ensure vault exists and any pending closure is cancelled
      const depositAmount = new anchor.BN(100 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Successfully initiates account closure", async () => {

      const vaultInitialSol = await provider.connection.getBalance(userVault);

      // Execute the initiate_closure instruction, and record the slot
      const txSig = await program.methods
        .initiateClosure()
        .rpc();
      let confirmation = await provider.connection.confirmTransaction(txSig);
      const slotProcessed = confirmation.context.slot;

      // Record the final vault balance and slot
      const vaultFinalSol = await provider.connection.getBalance(userVault);
      const vaultData = await program.account.userVault.fetch(userVault);

      // Assert: balance has not changed
      assert.equal(
        vaultFinalSol,
        vaultInitialSol,
        "Vault amount should not change"
      );

      // Assert: proper closing slot was stored
      assert.equal(
        vaultData.closingAt.toNumber(),
        slotProcessed + CLOSING_PERIOD,
        "Closing slot should be current slot plus cooldown period"
      );
    });

    it("Fails when account is already marked for closure", async () => {
      // Initiate closure once
      const txSig = await program.methods
        .initiateClosure()
        .rpc();
      await provider.connection.confirmTransaction(txSig);

      // Second initiation should fail
      try {
        await program.methods
          .initiateClosure()
          .rpc();
        assert.fail("Should have failed with AlreadyClosing");
      } catch (err) {
        assert.include(
          err.message,
          "AlreadyClosing",
          "Should fail with AlreadyClosing error"
        );
      }
    });
  });

  describe.skip("finalize_closure", () => { // Skipped: long-running test (waits for cooldown period)
    beforeEach(async () => {
      // Deposit to ensure vault exists and any pending closure is cancelled
      const depositAmount = new anchor.BN(100 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Successfully closes account and returns funds", async () => {
      const userInitialSol = await provider.connection.getBalance(user);
      const vaultInitialSol = await provider.connection.getBalance(userVault);

      // Initiate closure
      const txSig = await program.methods.initiateClosure().rpc();
      const confirmation = await provider.connection.confirmTransaction(txSig);
      const closingSlot = confirmation.context.slot + CLOSING_PERIOD;

      // Wait for the cooldown period to pass
      await waitForSlot(closingSlot);

      // Finalize the closure
      await program.methods.finalizeClosure().rpc();

      // Verify vault account is closed (no longer exists)
      const vaultAccountInfo = await provider.connection.getAccountInfo(userVault);
      assert.isNull(vaultAccountInfo, "Vault account should be closed");

      // Verify user got their funds back (minus transaction fees)
      const userFinalSol = await provider.connection.getBalance(user);
      assert.isAbove(
        userFinalSol,
        userInitialSol - 20000, // Allow for transaction fees
        "User should have received funds back"
      );
    });

    it("Fails when closure not initiated", async () => {
      try {
        await program.methods.finalizeClosure().rpc();
        assert.fail("Should have failed with ClosingNotInitiated");
      } catch (err) {
        assert.include(
          err.message,
          "ClosingNotInitiated",
          "Should fail with ClosingNotInitiated error"
        );
      }
    });

    it("Fails when cooldown period has not elapsed", async () => {
      // Initiate closure
      await program.methods.initiateClosure().rpc();

      // Try to finalize immediately (before cooldown)
      try {
        await program.methods.finalizeClosure().rpc();
        assert.fail("Should have failed with UnripeForClosing");
      } catch (err) {
        assert.include(
          err.message,
          "UnripeForClosing",
          "Should fail with UnripeForClosing error"
        );
      }
    });
  });

  describe("deposit cancels closure", () => {
    before(async () => {
      // Ensure vault exists
      const depositAmount = new anchor.BN(100 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();
    });

    it("Deposit cancels pending closure", async () => {
      // Initiate closure
      await program.methods.initiateClosure().rpc();

      // Verify closure is pending
      let vaultData = await program.account.userVault.fetch(userVault);
      assert.isNotNull(vaultData.closingAt, "Closure should be pending");

      // Make a deposit
      const depositAmount = new anchor.BN(50 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods.deposit(depositAmount).rpc();

      // Verify closure is cancelled
      vaultData = await program.account.userVault.fetch(userVault);
      assert.isNull(vaultData.closingAt, "Closure should be cancelled after deposit");
    });
  });

  describe("settle_payment_v2", () => {
    let treasuryAccounts: anchor.web3.PublicKey[];
    let marketplaceServiceKeypair: anchor.web3.Keypair;
    // For v2 tests, we need a user keypair to sign messages
    let testUserKeypair: anchor.web3.Keypair;
    let testUserVault: anchor.web3.PublicKey;

    // Helper to create the signed message for settle_payment_v2
    function createSettleV2Message(
      slot: bigint,
      cus: bigint,
      pricePerCu: bigint,
      nonce: number
    ): Uint8Array {
      const message = new Uint8Array(28);
      const view = new DataView(message.buffer);
      view.setBigUint64(0, slot, true); // little-endian
      view.setBigUint64(8, cus, true);
      view.setBigUint64(16, pricePerCu, true);
      view.setUint32(24, nonce, true);
      return message;
    }

    // Helper to create Ed25519 signature instruction
    async function createEd25519Instruction(
      keypair: anchor.web3.Keypair,
      message: Uint8Array
    ) {
      // @noble/ed25519 expects only the 32-byte private key (first half of secretKey)
      const privateKey = keypair.secretKey.slice(0, 32);
      const signature = await ed.signAsync(message, privateKey);
      return Ed25519Program.createInstructionWithPublicKey({
        publicKey: keypair.publicKey.toBytes(),
        message: message,
        signature: signature,
      });
    }

    before(async () => {
      marketplaceServiceKeypair = loadMarketplaceServiceKeypair();
      treasuryAccounts = loadTreasuryKeypairs().map((kp) => kp.publicKey);

      // Create a new user keypair for v2 tests (we need access to secret key for signing)
      testUserKeypair = anchor.web3.Keypair.generate();

      // Derive the vault PDA for the test user
      [testUserVault] = anchor.web3.PublicKey.findProgramAddressSync(
        [Buffer.from("user-vault"), testUserKeypair.publicKey.toBuffer()],
        program.programId
      );

      // Airdrop SOL to marketplace service for transaction fees
      const airdropMarketplace = await provider.connection.requestAirdrop(
        marketplaceServiceKeypair.publicKey,
        2 * anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(airdropMarketplace);

      // Airdrop SOL to test user
      const airdropUser = await provider.connection.requestAirdrop(
        testUserKeypair.publicKey,
        10000 * anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(airdropUser);

      // Initialize vault with a deposit from the test user
      const depositAmount = new anchor.BN(5000 * anchor.web3.LAMPORTS_PER_SOL);
      await program.methods
        .deposit(depositAmount)
        .accounts({
          user: testUserKeypair.publicKey,
        })
        .signers([testUserKeypair])
        .rpc();
    });

    it("Successfully settles payment with valid user signature", async () => {
      const currentSlot = await provider.connection.getSlot();
      const slot = BigInt(currentSlot);
      const cus = BigInt(1000);
      const pricePerCu = BigInt(anchor.web3.LAMPORTS_PER_SOL); // 1 SOL per CU
      const nonce = 1;
      const expectedAmount = Number(cus * pricePerCu);

      // Record initial balances
      const vaultInitialSol = await provider.connection.getBalance(testUserVault);
      const treasuryInitialSol = await provider.connection.getBalance(treasuryAccounts[0]);

      // Create signed message
      const message = createSettleV2Message(slot, cus, pricePerCu, nonce);
      const ed25519Ix = await createEd25519Instruction(testUserKeypair, message);

      // Build transaction with Ed25519 instruction followed by settle_payment_v2
      const tx = new anchor.web3.Transaction();
      tx.add(ed25519Ix);
      tx.add(
        await program.methods
          .settlePaymentV2(
            testUserKeypair.publicKey,
            new anchor.BN(slot.toString()),
            new anchor.BN(cus.toString()),
            new anchor.BN(pricePerCu.toString()),
            nonce
          )
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            userVault: testUserVault,
            treasuryAccount: treasuryAccounts[0],
            instructionSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
          })
          .instruction()
      );

      // Send transaction
      await provider.sendAndConfirm(tx, [marketplaceServiceKeypair]);

      // Verify balances
      const vaultFinalSol = await provider.connection.getBalance(testUserVault);
      const treasuryFinalSol = await provider.connection.getBalance(treasuryAccounts[0]);

      assert.equal(
        vaultFinalSol,
        vaultInitialSol - expectedAmount,
        "Vault balance should decrease by amount"
      );
      assert.equal(
        treasuryFinalSol,
        treasuryInitialSol + expectedAmount,
        "Treasury balance should increase by amount"
      );
    });

    it("Fails when called by unauthorized marketplace account", async () => {
      const unauthorizedKeypair = anchor.web3.Keypair.generate();
      const airdropSig = await provider.connection.requestAirdrop(
        unauthorizedKeypair.publicKey,
        anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(airdropSig);

      const currentSlot = await provider.connection.getSlot();
      const slot = BigInt(currentSlot);
      const cus = BigInt(100);
      const pricePerCu = BigInt(anchor.web3.LAMPORTS_PER_SOL);
      const nonce = 2;

      const message = createSettleV2Message(slot, cus, pricePerCu, nonce);
      const ed25519Ix = await createEd25519Instruction(testUserKeypair, message);

      const tx = new anchor.web3.Transaction();
      tx.add(ed25519Ix);
      tx.add(
        await program.methods
          .settlePaymentV2(
            testUserKeypair.publicKey,
            new anchor.BN(slot.toString()),
            new anchor.BN(cus.toString()),
            new anchor.BN(pricePerCu.toString()),
            nonce
          )
          .accounts({
            marketplaceAuthority: unauthorizedKeypair.publicKey,
            userVault: testUserVault,
            treasuryAccount: treasuryAccounts[0],
            instructionSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
          })
          .instruction()
      );

      try {
        await provider.sendAndConfirm(tx, [unauthorizedKeypair]);
        assert.fail("Should have failed with UnauthorizedMarketplace");
      } catch (err) {
        assert.include(
          err.message,
          "UnauthorizedMarketplace",
          "Should fail with UnauthorizedMarketplace error"
        );
      }
    });

    it("Fails when Ed25519 instruction is missing", async () => {
      const currentSlot = await provider.connection.getSlot();
      const slot = BigInt(currentSlot);
      const cus = BigInt(100);
      const pricePerCu = BigInt(anchor.web3.LAMPORTS_PER_SOL);
      const nonce = 3;

      // Build transaction WITHOUT Ed25519 instruction
      const tx = new anchor.web3.Transaction();
      tx.add(
        await program.methods
          .settlePaymentV2(
            testUserKeypair.publicKey,
            new anchor.BN(slot.toString()),
            new anchor.BN(cus.toString()),
            new anchor.BN(pricePerCu.toString()),
            nonce
          )
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            userVault: testUserVault,
            treasuryAccount: treasuryAccounts[0],
            instructionSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
          })
          .instruction()
      );

      try {
        await provider.sendAndConfirm(tx, [marketplaceServiceKeypair]);
        assert.fail("Should have failed with MissingEd25519Instruction");
      } catch (err) {
        // The error might be about loading the instruction at index 0 (which is our settle instruction, not ed25519)
        assert.include(
          err.message,
          "InvalidEd25519Program",
          "Should fail because instruction at index 0 is not Ed25519"
        );
      }
    });

    it("Fails when signed by wrong user", async () => {
      const wrongUserKeypair = anchor.web3.Keypair.generate();

      const currentSlot = await provider.connection.getSlot();
      const slot = BigInt(currentSlot);
      const cus = BigInt(100);
      const pricePerCu = BigInt(anchor.web3.LAMPORTS_PER_SOL);
      const nonce = 4;

      // Sign with wrong user's key
      const message = createSettleV2Message(slot, cus, pricePerCu, nonce);
      const ed25519Ix = await createEd25519Instruction(wrongUserKeypair, message);

      const tx = new anchor.web3.Transaction();
      tx.add(ed25519Ix);
      tx.add(
        await program.methods
          .settlePaymentV2(
            testUserKeypair.publicKey, // Claiming it's testUserKeypair
            new anchor.BN(slot.toString()),
            new anchor.BN(cus.toString()),
            new anchor.BN(pricePerCu.toString()),
            nonce
          )
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            userVault: testUserVault,
            treasuryAccount: treasuryAccounts[0],
            instructionSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
          })
          .instruction()
      );

      try {
        await provider.sendAndConfirm(tx, [marketplaceServiceKeypair]);
        assert.fail("Should have failed with SignerMismatch");
      } catch (err) {
        assert.include(
          err.message,
          "SignerMismatch",
          "Should fail with SignerMismatch error"
        );
      }
    });

    it("Fails with expired signature (slot too old)", async () => {
      const currentSlot = await provider.connection.getSlot();
      // Use a slot that's more than 150 slots in the past
      const slot = BigInt(Math.max(0, currentSlot - 200));
      const cus = BigInt(100);
      const pricePerCu = BigInt(anchor.web3.LAMPORTS_PER_SOL);
      const nonce = 5;

      const message = createSettleV2Message(slot, cus, pricePerCu, nonce);
      const ed25519Ix = await createEd25519Instruction(testUserKeypair, message);

      const tx = new anchor.web3.Transaction();
      tx.add(ed25519Ix);
      tx.add(
        await program.methods
          .settlePaymentV2(
            testUserKeypair.publicKey,
            new anchor.BN(slot.toString()),
            new anchor.BN(cus.toString()),
            new anchor.BN(pricePerCu.toString()),
            nonce
          )
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            userVault: testUserVault,
            treasuryAccount: treasuryAccounts[0],
            instructionSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
          })
          .instruction()
      );

      try {
        await provider.sendAndConfirm(tx, [marketplaceServiceKeypair]);
        assert.fail("Should have failed with SignatureExpired");
      } catch (err) {
        assert.include(
          err.message,
          "SignatureExpired",
          "Should fail with SignatureExpired error"
        );
      }
    });

    it("Fails with insufficient balance", async () => {
      const currentSlot = await provider.connection.getSlot();
      const slot = BigInt(currentSlot);
      // Request more than what's in the vault
      const cus = BigInt(1000000);
      const pricePerCu = BigInt(1000 * anchor.web3.LAMPORTS_PER_SOL);
      const nonce = 6;

      const message = createSettleV2Message(slot, cus, pricePerCu, nonce);
      const ed25519Ix = await createEd25519Instruction(testUserKeypair, message);

      const tx = new anchor.web3.Transaction();
      tx.add(ed25519Ix);
      tx.add(
        await program.methods
          .settlePaymentV2(
            testUserKeypair.publicKey,
            new anchor.BN(slot.toString()),
            new anchor.BN(cus.toString()),
            new anchor.BN(pricePerCu.toString()),
            nonce
          )
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            userVault: testUserVault,
            treasuryAccount: treasuryAccounts[0],
            instructionSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
          })
          .instruction()
      );

      try {
        await provider.sendAndConfirm(tx, [marketplaceServiceKeypair]);
        assert.fail("Should have failed with InsufficientBalance");
      } catch (err) {
        assert.include(
          err.message,
          "InsufficientBalance",
          "Should fail with InsufficientBalance error"
        );
      }
    });

    it("Fails with parameter tampering (signed cus differs from submitted)", async () => {
      const currentSlot = await provider.connection.getSlot();
      const slot = BigInt(currentSlot);
      const signedCus = BigInt(100);
      const submittedCus = BigInt(200); // Different from signed
      const pricePerCu = BigInt(anchor.web3.LAMPORTS_PER_SOL);
      const nonce = 7;

      // Sign with signedCus
      const message = createSettleV2Message(slot, signedCus, pricePerCu, nonce);
      const ed25519Ix = await createEd25519Instruction(testUserKeypair, message);

      // Submit with submittedCus
      const tx = new anchor.web3.Transaction();
      tx.add(ed25519Ix);
      tx.add(
        await program.methods
          .settlePaymentV2(
            testUserKeypair.publicKey,
            new anchor.BN(slot.toString()),
            new anchor.BN(submittedCus.toString()), // Tampered
            new anchor.BN(pricePerCu.toString()),
            nonce
          )
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            userVault: testUserVault,
            treasuryAccount: treasuryAccounts[0],
            instructionSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
          })
          .instruction()
      );

      try {
        await provider.sendAndConfirm(tx, [marketplaceServiceKeypair]);
        assert.fail("Should have failed with InvalidEd25519InstructionData");
      } catch (err) {
        assert.include(
          err.message,
          "InvalidEd25519InstructionData",
          "Should fail with InvalidEd25519InstructionData error"
        );
      }
    });

    it("Fails with zero amount (cus = 0)", async () => {
      const currentSlot = await provider.connection.getSlot();
      const slot = BigInt(currentSlot);
      const cus = BigInt(0); // Zero CUs
      const pricePerCu = BigInt(anchor.web3.LAMPORTS_PER_SOL);
      const nonce = 8;

      const message = createSettleV2Message(slot, cus, pricePerCu, nonce);
      const ed25519Ix = await createEd25519Instruction(testUserKeypair, message);

      const tx = new anchor.web3.Transaction();
      tx.add(ed25519Ix);
      tx.add(
        await program.methods
          .settlePaymentV2(
            testUserKeypair.publicKey,
            new anchor.BN(slot.toString()),
            new anchor.BN(cus.toString()),
            new anchor.BN(pricePerCu.toString()),
            nonce
          )
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            userVault: testUserVault,
            treasuryAccount: treasuryAccounts[0],
            instructionSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
          })
          .instruction()
      );

      try {
        await provider.sendAndConfirm(tx, [marketplaceServiceKeypair]);
        assert.fail("Should have failed with ZeroSettlement");
      } catch (err) {
        assert.include(
          err.message,
          "ZeroSettlement",
          "Should fail with ZeroSettlement error"
        );
      }
    });

    it("Fails with slot too far in the future", async () => {
      const currentSlot = await provider.connection.getSlot();
      // Use a slot that's more than 5 slots in the future
      const slot = BigInt(currentSlot + 100);
      const cus = BigInt(100);
      const pricePerCu = BigInt(anchor.web3.LAMPORTS_PER_SOL);
      const nonce = 9;

      const message = createSettleV2Message(slot, cus, pricePerCu, nonce);
      const ed25519Ix = await createEd25519Instruction(testUserKeypair, message);

      const tx = new anchor.web3.Transaction();
      tx.add(ed25519Ix);
      tx.add(
        await program.methods
          .settlePaymentV2(
            testUserKeypair.publicKey,
            new anchor.BN(slot.toString()),
            new anchor.BN(cus.toString()),
            new anchor.BN(pricePerCu.toString()),
            nonce
          )
          .accounts({
            marketplaceAuthority: marketplaceServiceKeypair.publicKey,
            userVault: testUserVault,
            treasuryAccount: treasuryAccounts[0],
            instructionSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
          })
          .instruction()
      );

      try {
        await provider.sendAndConfirm(tx, [marketplaceServiceKeypair]);
        assert.fail("Should have failed with SlotTooFarInFuture");
      } catch (err) {
        assert.include(
          err.message,
          "SlotTooFarInFuture",
          "Should fail with SlotTooFarInFuture error"
        );
      }
    });
  });
});
