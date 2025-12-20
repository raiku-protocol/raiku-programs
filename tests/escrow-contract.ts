import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { EscrowContract } from "../target/types/escrow_contract";
import { assert } from "chai";

//TODO copied from rust code. How to access it from the IDL.
const CLOSING_PERIOD = 100;

describe("escrow contract", () => {
  anchor.setProvider(anchor.AnchorProvider.env());

  const program = anchor.workspace.escrowContract as Program<EscrowContract>;
  const provider = anchor.AnchorProvider.env();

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
      const user = provider.wallet.publicKey;

      let userInitialSol = await provider.connection.getBalance(user);
      assert.isAbove(userInitialSol, depositAmount);

      // Make the deposit
      await program.methods.deposit(new anchor.BN(depositAmount)).rpc();

      const [userVault] = anchor.web3.PublicKey.findProgramAddressSync(
        [Buffer.from("user-vault"), user.toBuffer()],
        program.programId
      );

      const vaultAccount = await program.account.userVault.fetch(userVault);
      assert.equal(
        vaultAccount.owner.toString(),
        user.toString(),
        "Vault owner should match user"
      );

      // Fetch final balances and calculate rent exemption
      const userfinalSol = await provider.connection.getBalance(user);
      const vaultfinalSol = await provider.connection.getBalance(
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
        userfinalSol,
        userInitialSol - depositAmount - vaultRentExemption - fee,
        "User token balance should be reduced"
      );

      assert.equal(
        vaultfinalSol,
        depositAmount + vaultRentExemption,
        "Vault token balance should match deposit amount"
      );
    });
  });

  describe("settle_payment", () => {
    let user: anchor.web3.PublicKey;
    let userVault: anchor.web3.PublicKey;
    let treasuryAccounts: anchor.web3.PublicKey[];
    let marketplaceServiceKeypair: anchor.web3.Keypair;

    before(async () => {
      marketplaceServiceKeypair = loadMarketplaceServiceKeypair();
      treasuryAccounts = loadTreasuryKeypairs().map((kp) => kp.publicKey);
      user = provider.wallet.publicKey;

      // Airdrop SOL to marketplace service for transaction fees
      const airdropSig = await provider.connection.requestAirdrop(
        marketplaceServiceKeypair.publicKey,
        2 * anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(airdropSig);

      // Initialize vault with a deposit from the user
      const depositAmount = new anchor.BN(5000 * 10 ** 9);
      await program.methods.deposit(depositAmount).rpc();

      // Derive userVault PDA
      [userVault] = anchor.web3.PublicKey.findProgramAddressSync(
        [Buffer.from("user-vault"), user.toBuffer()],
        program.programId
      );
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

      console.log("finished executing the call");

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
    //TODO move these initializations one level higher because they
    // are cheap and repeated too frequently.
    // But do it on a separate topic branch.
    let user: anchor.web3.PublicKey;
    let userVault: anchor.web3.PublicKey;

    before(async () => {
      user = provider.wallet.publicKey;

      // Initialize vault with a deposit from the user
      const depositAmount = new anchor.BN(5000 * 10 ** 9);
      await program.methods.deposit(depositAmount).rpc();

      // Derive userVault PDA
      [userVault] = anchor.web3.PublicKey.findProgramAddressSync(
        [Buffer.from("user-vault"), user.toBuffer()],
        program.programId
      );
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
        "Treasury token balance should increase"
      );
    });

    //TODO: I thought these are supposed to run independently. This one
    // only passes if I skip the one before it. It seems like the initialize
    // closure call in the previous test affects this test.
    it("Fails when account is already marked for closure", async () => {
      // Initiate closure once
      const txSig = await program.methods
        .initiateClosure()
        .rpc();

      await provider.connection.confirmTransaction(txSig);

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

    it.skip("Fails when the wrong vault PDA is supplied.", async () => {
      //TODO
      // I don't know how to test this. Anchor is "smart" enough that
      // it prevents users fro mmaking this mistake. But I want to
      // make the mistkae to be sure the contract handles it properly.

      // Similarly, when the correct vault address is supplied, but the
      // vault does not exist.

      // We also need a test like this for deposit.

    });
  });


  describe("finalize_closure", () => {
    let user: anchor.web3.PublicKey;
    let userVault: anchor.web3.PublicKey;
    let slot_closing_was_initialized; //TODO type?


    before(async () => {
      user = provider.wallet.publicKey;

      // Initialize vault with a deposit from the user
      const depositAmount = new anchor.BN(5000 * 10 ** 9);
      await program.methods.deposit(depositAmount).rpc();

      // Derive userVault PDA
      [userVault] = anchor.web3.PublicKey.findProgramAddressSync(
        [Buffer.from("user-vault"), user.toBuffer()],
        program.programId
      );
    });

    it("Successfully close", async () => {

      const vaultInitialSol = await provider.connection.getBalance(userVault);

      // Execute the initiate_closure instruction, and record the slot
      const txSig = await program.methods
        .initiateClosure()
        .rpc();
      let confirmation = await provider.connection.confirmTransaction(txSig);
      const slotProcessed = confirmation.context.slot;

      //TODO how can I run time forward or wait for a particular slot
      // before finalizing

      //TODO Send the finalize instruction

      // Record the final vault balance and slot
      const vaultFinalSol = await provider.connection.getBalance(userVault);
      const vaultData = await program.account.userVault.fetch(userVault);

      // TODO Assert: User got their money back
      // assert.equal(
      //   userFinalSol,
      //   vaultInitialSol,
      //   "Users balance should return to original except for transaction fees"
      // );

      // TODO Assert: vault PDA is gone from storage

    });

    it.skip("Closure not initiated", async () => {
      const vaultInitialSol = await provider.connection.getBalance(userVault);

      // Execute the finalize_closure instruction.
      // Noted that closure has never been initialized
      await program.methods
        .finalizeClosure()
        .rpc();

      // Assert the error - had trouble with that before TODO
      // Assert that the balance hasn't changed? Or is that overkill?

      
    })

    it.skip("Closure initiated but not yet ripe", async () => {} )
  });
});
