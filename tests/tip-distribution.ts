import * as anchor from "@anchor-lang/core";
import { Program } from "@anchor-lang/core";
import type { TipDistribution } from "../target/types/tip_distribution.ts";
import { assert } from "chai";
import "dotenv/config";
import {
  Keypair,
  LAMPORTS_PER_SOL,
  PublicKey,
  sendAndConfirmTransaction,
  SystemProgram,
  VoteInit,
  VoteProgram,
} from "@solana/web3.js";
import { BN } from "bn.js";
import { KeccakMerkleTree, type TreeNode } from "./utils/keccak-merkle-tree.ts";

describe("tip-distribution", () => {
  // Use a custom provider with longer confirmation timeout for CI stability
  const connection = new anchor.web3.Connection(
    anchor.AnchorProvider.env().connection.rpcEndpoint,
    { commitment: "confirmed", confirmTransactionInitialTimeout: 120000 }
  );
  const wallet = anchor.AnchorProvider.env().wallet;
  const provider = new anchor.AnchorProvider(connection, wallet, {
    commitment: "confirmed",
    preflightCommitment: "confirmed",
  });
  anchor.setProvider(provider);

  const program = anchor.workspace.tipDistribution as Program<TipDistribution>;

  let configPda: anchor.web3.PublicKey;
  let authority: anchor.web3.Keypair;
  let expiredFundsAccount: anchor.web3.Keypair;

  // Helper function to generate and fund a keypair
  async function generateAccount(lamports: number): Promise<Keypair> {
    const keypair = Keypair.generate();
    const signature = await provider.connection.requestAirdrop(keypair.publicKey, lamports);
    await provider.connection.confirmTransaction(signature, "confirmed");
    return keypair;
  }

  // Helper function to create a validator identity and vote account
  async function createValidatorAndVoteAccount(): Promise<{
    validatorIdentity: Keypair;
    voteAccount: Keypair;
  }> {
    // Create validator identity with enough SOL
    const validatorIdentity = await generateAccount(100 * LAMPORTS_PER_SOL);
    const voteAccount = Keypair.generate();

    // Create vote account with validator identity
    const voteInit = new VoteInit(
      validatorIdentity.publicKey, // node_pubkey
      validatorIdentity.publicKey, // authorized_voter
      validatorIdentity.publicKey, // authorized_withdrawer
      0 // commission
    );

    const lamports = await provider.connection.getMinimumBalanceForRentExemption(VoteProgram.space);

    const tx = VoteProgram.createAccount({
      fromPubkey: validatorIdentity.publicKey,
      votePubkey: voteAccount.publicKey,
      voteInit,
      lamports: lamports + 10 * LAMPORTS_PER_SOL,
    });

    // Override space for timely vote credits layout (3762 bytes instead of default)
    tx.instructions[0] = SystemProgram.createAccount({
      fromPubkey: validatorIdentity.publicKey,
      newAccountPubkey: voteAccount.publicKey,
      lamports: lamports + 10 * LAMPORTS_PER_SOL,
      space: 3762, // timely vote credits has a new vote account layout
      programId: VoteProgram.programId,
    });

    await sendAndConfirmTransaction(provider.connection, tx, [
      validatorIdentity,
      voteAccount,
    ]);

    return { validatorIdentity, voteAccount };
  }

  // Helper function to derive TDA PDA
  function deriveTdaPda(voteAccountPubkey: PublicKey, epoch: number): [PublicKey, number] {
    return PublicKey.findProgramAddressSync(
      [
        Buffer.from("TIP_DISTRIBUTION_ACCOUNT"),
        voteAccountPubkey.toBuffer(),
        new BN(epoch).toArrayLike(Buffer, "le", 8),
      ],
      program.programId
    );
  }

  // Helper function to derive ClaimStatus PDA
  function deriveClaimStatusPda(claimant: PublicKey, tdaPda: PublicKey): [PublicKey, number] {
    return PublicKey.findProgramAddressSync(
      [Buffer.from("CLAIM_STATUS"), claimant.toBuffer(), tdaPda.toBuffer()],
      program.programId
    );
  }

  // initialize_tip_distribution_account requires the supplied epoch to match
  // the validator's current epoch when the tx lands. With slots_per_epoch=32 in
  // Anchor.toml each epoch lasts ~13s, so a tx submitted near the boundary can
  // land in the next epoch and fail with InvalidEpoch. Wait until enough slots
  // remain in the current epoch for the tx to confirm safely.
  async function epochWithSlack(minSlackSlots: number = 12): Promise<number> {
    while (true) {
      const info = await provider.connection.getEpochInfo();
      if (info.slotsInEpoch - info.slotIndex >= minSlackSlots) {
        return info.epoch;
      }
      await new Promise((r) => setTimeout(r, 250));
    }
  }

  // Helper function to initialize a TDA
  async function initializeTDA(
    validatorIdentity: Keypair,
    voteAccount: Keypair,
    merkleRootUploadAuthority: PublicKey,
    validatorCommissionBps: number = 500
  ): Promise<{ tdaPda: PublicKey; epoch: number }> {
    const epoch = await epochWithSlack();

    const [tdaPda] = deriveTdaPda(voteAccount.publicKey, epoch);

    await program.methods
      .initializeTipDistributionAccount(
        merkleRootUploadAuthority,
        validatorCommissionBps,
        new BN(epoch)
      )
      .accounts({
        config: configPda,
        tipDistributionAccount: tdaPda,
        validatorVoteAccount: voteAccount.publicKey,
        signer: validatorIdentity.publicKey,
        systemProgram: SystemProgram.programId,
      })
      .signers([validatorIdentity])
      .rpc();

    return { tdaPda, epoch };
  }

  // Helper function to setup a TDA with funds and uploaded merkle root
  async function setupWithMerkleRoot(entries: TreeNode[]): Promise<{
    validatorIdentity: Keypair;
    voteAccount: Keypair;
    merkleRootUploadAuthority: Keypair;
    tdaPda: PublicKey;
    epoch: number;
    tree: KeccakMerkleTree;
    root: Uint8Array;
    totalAmount: BN;
  }> {
    const { validatorIdentity, voteAccount } = await createValidatorAndVoteAccount();
    const merkleRootUploadAuthority = await generateAccount(1 * LAMPORTS_PER_SOL);

    const { tdaPda, epoch } = await initializeTDA(
      validatorIdentity,
      voteAccount,
      merkleRootUploadAuthority.publicKey
    );

    // Calculate total amount and fund TDA
    const totalAmount = entries.reduce(
      (sum, entry) => sum.add(entry.amount),
      new BN(0)
    );

    // Airdrop to TDA (need extra for rent)
    const airdropSig = await provider.connection.requestAirdrop(
      tdaPda,
      totalAmount.toNumber() + LAMPORTS_PER_SOL
    );
    await provider.connection.confirmTransaction(airdropSig, "confirmed");

    // Build merkle tree
    const tree = new KeccakMerkleTree(entries);
    const root = tree.getRoot();

    // Upload merkle root
    await program.methods
      .uploadMerkleRoot(
        Array.from(root) as number[],
        totalAmount,
        new BN(entries.length),
        new BN(epoch)
      )
      .accounts({
        tipDistributionAccount: tdaPda,
        validatorVoteAccount: voteAccount.publicKey,
        signer: merkleRootUploadAuthority.publicKey,
      })
      .signers([merkleRootUploadAuthority])
      .rpc();

    return {
      validatorIdentity,
      voteAccount,
      merkleRootUploadAuthority,
      tdaPda,
      epoch,
      tree,
      root,
      totalAmount,
    };
  }

  before(async () => {
    // Derive the config PDA
    [configPda] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from("CONFIG_ACCOUNT")],
      program.programId
    );

    // Create keypairs for authority and expired funds account
    authority = anchor.web3.Keypair.generate();
    expiredFundsAccount = anchor.web3.Keypair.generate();

    // Fund the authority account for later use
    const signature = await provider.connection.requestAirdrop(
      authority.publicKey,
      10 * anchor.web3.LAMPORTS_PER_SOL
    );
    await provider.connection.confirmTransaction(signature);
  });

  describe("initialize", () => {
    it("initializes config successfully", async () => {
      const numEpochsValid = new BN(3);
      const maxValidatorCommissionBps = 1000; // 10%

      await program.methods
        .initialize(
          authority.publicKey,
          expiredFundsAccount.publicKey,
          numEpochsValid,
          maxValidatorCommissionBps
        )
        .accounts({
          config: configPda,
          systemProgram: anchor.web3.SystemProgram.programId,
          initializer: provider.wallet.publicKey,
        })
        .rpc();

      // Verify the config was created correctly
      const config = await program.account.config.fetch(configPda);
      assert.equal(
        config.authority.toString(),
        authority.publicKey.toString(),
        "Authority should match"
      );
      assert.equal(
        config.expiredFundsAccount.toString(),
        expiredFundsAccount.publicKey.toString(),
        "Expired funds account should match"
      );
      assert.equal(
        config.numEpochsValid.toNumber(),
        numEpochsValid.toNumber(),
        "Num epochs valid should match"
      );
      assert.equal(
        config.maxValidatorCommissionBps,
        maxValidatorCommissionBps,
        "Max validator commission bps should match"
      );
    });

    it("fails to initialize twice", async () => {
      const numEpochsValid = new BN(3);
      const maxValidatorCommissionBps = 1000;

      try {
        await program.methods
          .initialize(
            authority.publicKey,
            expiredFundsAccount.publicKey,
            numEpochsValid,
            maxValidatorCommissionBps
          )
          .accounts({
            config: configPda,
            systemProgram: anchor.web3.SystemProgram.programId,
            initializer: provider.wallet.publicKey,
          })
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        // Expected - account already exists
        assert.include(err.message, "already in use");
      }
    });
  });

  describe("update_config", () => {
    it("updates config successfully as authority", async () => {
      const newExpiredFundsAccount = anchor.web3.Keypair.generate();
      const newNumEpochsValid = new BN(5);
      const newMaxValidatorCommissionBps = 2000; // 20%

      await program.methods
        .updateConfig({
          authority: authority.publicKey,
          expiredFundsAccount: newExpiredFundsAccount.publicKey,
          numEpochsValid: newNumEpochsValid,
          maxValidatorCommissionBps: newMaxValidatorCommissionBps,
        })
        .accounts({
          config: configPda,
          authority: authority.publicKey,
        })
        .signers([authority])
        .rpc();

      // Verify the config was updated
      const config = await program.account.config.fetch(configPda);
      assert.equal(
        config.expiredFundsAccount.toString(),
        newExpiredFundsAccount.publicKey.toString(),
        "Expired funds account should be updated"
      );
      assert.equal(
        config.numEpochsValid.toNumber(),
        newNumEpochsValid.toNumber(),
        "Num epochs valid should be updated"
      );
      assert.equal(
        config.maxValidatorCommissionBps,
        newMaxValidatorCommissionBps,
        "Max validator commission bps should be updated"
      );
    });

    it("fails to update config with wrong authority", async () => {
      const wrongAuthority = anchor.web3.Keypair.generate();

      // Fund the wrong authority
      const signature = await provider.connection.requestAirdrop(
        wrongAuthority.publicKey,
        1 * anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(signature);

      const currentConfig = await program.account.config.fetch(configPda);

      try {
        await program.methods
          .updateConfig({
            authority: currentConfig.authority,
            expiredFundsAccount: currentConfig.expiredFundsAccount,
            numEpochsValid: currentConfig.numEpochsValid,
            maxValidatorCommissionBps: currentConfig.maxValidatorCommissionBps,
          })
          .accounts({
            config: configPda,
            authority: wrongAuthority.publicKey,
          })
          .signers([wrongAuthority])
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        assert.include(err.message, "Unauthorized");
      }
    });

    it("fails to update config with invalid num_epochs_valid (0)", async () => {
      const currentConfig = await program.account.config.fetch(configPda);

      try {
        await program.methods
          .updateConfig({
            authority: authority.publicKey,
            expiredFundsAccount: currentConfig.expiredFundsAccount,
            numEpochsValid: new BN(0), // Invalid: must be > 0
            maxValidatorCommissionBps: currentConfig.maxValidatorCommissionBps,
          })
          .accounts({
            config: configPda,
            authority: authority.publicKey,
          })
          .signers([authority])
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        assert.include(err.message, "Account failed validation");
      }
    });

    it("fails to update config with invalid num_epochs_valid (> 10)", async () => {
      const currentConfig = await program.account.config.fetch(configPda);

      try {
        await program.methods
          .updateConfig({
            authority: authority.publicKey,
            expiredFundsAccount: currentConfig.expiredFundsAccount,
            numEpochsValid: new BN(11), // Invalid: must be <= 10
            maxValidatorCommissionBps: currentConfig.maxValidatorCommissionBps,
          })
          .accounts({
            config: configPda,
            authority: authority.publicKey,
          })
          .signers([authority])
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        assert.include(err.message, "Account failed validation");
      }
    });

    it("fails to update config with invalid max_validator_commission_bps (> 10000)", async () => {
      const currentConfig = await program.account.config.fetch(configPda);

      try {
        await program.methods
          .updateConfig({
            authority: authority.publicKey,
            expiredFundsAccount: currentConfig.expiredFundsAccount,
            numEpochsValid: currentConfig.numEpochsValid,
            maxValidatorCommissionBps: 10001, // Invalid: must be <= 10000
          })
          .accounts({
            config: configPda,
            authority: authority.publicKey,
          })
          .signers([authority])
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        assert.include(err.message, "Account failed validation");
      }
    });

    it("can transfer authority to new account", async () => {
      const newAuthority = anchor.web3.Keypair.generate();

      // Fund the new authority
      const signature = await provider.connection.requestAirdrop(
        newAuthority.publicKey,
        1 * anchor.web3.LAMPORTS_PER_SOL
      );
      await provider.connection.confirmTransaction(signature);

      const currentConfig = await program.account.config.fetch(configPda);

      // Transfer authority
      await program.methods
        .updateConfig({
          authority: newAuthority.publicKey, // New authority
          expiredFundsAccount: currentConfig.expiredFundsAccount,
          numEpochsValid: currentConfig.numEpochsValid,
          maxValidatorCommissionBps: currentConfig.maxValidatorCommissionBps,
        })
        .accounts({
          config: configPda,
          authority: authority.publicKey,
        })
        .signers([authority])
        .rpc();

      // Verify authority was transferred
      const updatedConfig = await program.account.config.fetch(configPda);
      assert.equal(
        updatedConfig.authority.toString(),
        newAuthority.publicKey.toString(),
        "Authority should be transferred"
      );

      // Old authority can no longer update
      try {
        await program.methods
          .updateConfig({
            authority: authority.publicKey,
            expiredFundsAccount: currentConfig.expiredFundsAccount,
            numEpochsValid: currentConfig.numEpochsValid,
            maxValidatorCommissionBps: currentConfig.maxValidatorCommissionBps,
          })
          .accounts({
            config: configPda,
            authority: authority.publicKey,
          })
          .signers([authority])
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        assert.include(err.message, "Unauthorized");
      }

      // New authority can update
      await program.methods
        .updateConfig({
          authority: newAuthority.publicKey,
          expiredFundsAccount: currentConfig.expiredFundsAccount,
          numEpochsValid: new BN(7),
          maxValidatorCommissionBps: currentConfig.maxValidatorCommissionBps,
        })
        .accounts({
          config: configPda,
          authority: newAuthority.publicKey,
        })
        .signers([newAuthority])
        .rpc();

      const finalConfig = await program.account.config.fetch(configPda);
      assert.equal(
        finalConfig.numEpochsValid.toNumber(),
        7,
        "New authority should be able to update"
      );
    });
  });

  describe("initialize_tip_distribution_account", () => {
    it("initializes TDA with valid vote account", async () => {
      const { validatorIdentity, voteAccount } = await createValidatorAndVoteAccount();
      const merkleRootUploadAuthority = Keypair.generate();

      const epochInfo = await provider.connection.getEpochInfo();
      const epoch = epochInfo.epoch;

      const [tdaPda] = deriveTdaPda(voteAccount.publicKey, epoch);

      await program.methods
        .initializeTipDistributionAccount(
          merkleRootUploadAuthority.publicKey,
          500, // 5% commission
          new BN(epoch)
        )
        .accounts({
          config: configPda,
          tipDistributionAccount: tdaPda,
          validatorVoteAccount: voteAccount.publicKey,
          signer: validatorIdentity.publicKey,
          systemProgram: SystemProgram.programId,
        })
        .signers([validatorIdentity])
        .rpc();

      // Verify TDA was created correctly
      const tda = await program.account.tipDistributionAccount.fetch(tdaPda);
      assert.equal(
        tda.validatorVoteAccount.toString(),
        voteAccount.publicKey.toString(),
        "Vote account should match"
      );
      assert.equal(
        tda.merkleRootUploadAuthority.toString(),
        merkleRootUploadAuthority.publicKey.toString(),
        "Merkle root upload authority should match"
      );
      assert.equal(tda.validatorCommissionBps, 500, "Commission should be 5%");
      assert.equal(tda.epochCreatedAt.toNumber(), epoch, "Epoch should match");
      assert.isNull(tda.merkleRoot, "Merkle root should be null initially");
    });

    it("fails with non-vote-program owned account", async () => {
      const fakeVoteAccount = anchor.web3.Keypair.generate();
      const merkleRootUploadAuthority = anchor.web3.Keypair.generate();
      const currentEpoch = (await provider.connection.getEpochInfo()).epoch;

      // Derive TDA PDA
      const [tdaPda] = anchor.web3.PublicKey.findProgramAddressSync(
        [
          Buffer.from("TIP_DISTRIBUTION_ACCOUNT"),
          fakeVoteAccount.publicKey.toBuffer(),
          new BN(currentEpoch).toArrayLike(Buffer, "le", 8),
        ],
        program.programId
      );

      try {
        await program.methods
          .initializeTipDistributionAccount(
            merkleRootUploadAuthority.publicKey,
            500, // 5% commission
            new BN(currentEpoch)
          )
          .accounts({
            config: configPda,
            tipDistributionAccount: tdaPda,
            validatorVoteAccount: fakeVoteAccount.publicKey,
            signer: provider.wallet.publicKey,
            systemProgram: anchor.web3.SystemProgram.programId,
          })
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        // Should fail because the account is not owned by the vote program
        assert.include(err.message, "ConstraintOwner");
      }
    });

    it("fails with wrong epoch", async () => {
      const { validatorIdentity, voteAccount } = await createValidatorAndVoteAccount();
      const merkleRootUploadAuthority = Keypair.generate();

      const epochInfo = await provider.connection.getEpochInfo();
      const wrongEpoch = epochInfo.epoch + 1;

      const [tdaPda] = deriveTdaPda(voteAccount.publicKey, wrongEpoch);

      try {
        await program.methods
          .initializeTipDistributionAccount(
            merkleRootUploadAuthority.publicKey,
            500,
            new BN(wrongEpoch)
          )
          .accounts({
            config: configPda,
            tipDistributionAccount: tdaPda,
            validatorVoteAccount: voteAccount.publicKey,
            signer: validatorIdentity.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .signers([validatorIdentity])
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        assert.include(err.message, "InvalidEpoch");
      }
    });

    it("fails when signer is not validator identity", async () => {
      const { voteAccount } = await createValidatorAndVoteAccount();
      const wrongSigner = await generateAccount(1 * LAMPORTS_PER_SOL);
      const merkleRootUploadAuthority = Keypair.generate();

      const epochInfo = await provider.connection.getEpochInfo();
      const epoch = epochInfo.epoch;

      const [tdaPda] = deriveTdaPda(voteAccount.publicKey, epoch);

      try {
        await program.methods
          .initializeTipDistributionAccount(
            merkleRootUploadAuthority.publicKey,
            500,
            new BN(epoch)
          )
          .accounts({
            config: configPda,
            tipDistributionAccount: tdaPda,
            validatorVoteAccount: voteAccount.publicKey,
            signer: wrongSigner.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .signers([wrongSigner])
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        assert.include(err.message, "Unauthorized");
      }
    });
  });

  describe("upload_merkle_root", () => {
    it("uploads merkle root successfully", async () => {
      const { validatorIdentity, voteAccount } = await createValidatorAndVoteAccount();
      const merkleRootUploadAuthority = await generateAccount(1 * LAMPORTS_PER_SOL);

      const { tdaPda, epoch } = await initializeTDA(
        validatorIdentity,
        voteAccount,
        merkleRootUploadAuthority.publicKey
      );

      const merkleRoot = Buffer.alloc(32, 1);
      const maxTotalClaim = new BN(1_000_000);
      const maxNumNodes = new BN(10);

      await program.methods
        .uploadMerkleRoot(Array.from(merkleRoot), maxTotalClaim, maxNumNodes, new BN(epoch))
        .accounts({
          tipDistributionAccount: tdaPda,
          validatorVoteAccount: voteAccount.publicKey,
          signer: merkleRootUploadAuthority.publicKey,
        })
        .signers([merkleRootUploadAuthority])
        .rpc();

      const tda = await program.account.tipDistributionAccount.fetch(tdaPda);
      assert.isNotNull(tda.merkleRoot, "Merkle root should be set");
      assert.deepEqual(
        tda.merkleRoot.root,
        Array.from(merkleRoot),
        "Merkle root should match"
      );
      assert.equal(
        tda.merkleRoot.maxTotalClaim.toNumber(),
        maxTotalClaim.toNumber(),
        "Max total claim should match"
      );
      assert.equal(
        tda.merkleRoot.maxNumNodes.toNumber(),
        maxNumNodes.toNumber(),
        "Max num nodes should match"
      );
    });

    it("fails with unauthorized signer", async () => {
      const { validatorIdentity, voteAccount } = await createValidatorAndVoteAccount();
      const merkleRootUploadAuthority = await generateAccount(1 * LAMPORTS_PER_SOL);
      const wrongSigner = await generateAccount(1 * LAMPORTS_PER_SOL);

      const { tdaPda, epoch } = await initializeTDA(
        validatorIdentity,
        voteAccount,
        merkleRootUploadAuthority.publicKey
      );

      const merkleRoot = Buffer.alloc(32, 1);

      try {
        await program.methods
          .uploadMerkleRoot(
            Array.from(merkleRoot),
            new BN(1_000_000),
            new BN(10),
            new BN(epoch)
          )
          .accounts({
            tipDistributionAccount: tdaPda,
            validatorVoteAccount: voteAccount.publicKey,
            signer: wrongSigner.publicKey,
          })
          .signers([wrongSigner])
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        assert.include(err.message, "Unauthorized");
      }
    });

    it("fails when merkle root already uploaded", async () => {
      const { validatorIdentity, voteAccount } = await createValidatorAndVoteAccount();
      const merkleRootUploadAuthority = await generateAccount(1 * LAMPORTS_PER_SOL);

      const { tdaPda, epoch } = await initializeTDA(
        validatorIdentity,
        voteAccount,
        merkleRootUploadAuthority.publicKey
      );

      const merkleRoot = Buffer.alloc(32, 1);

      // First upload succeeds
      await program.methods
        .uploadMerkleRoot(
          Array.from(merkleRoot),
          new BN(1_000_000),
          new BN(10),
          new BN(epoch)
        )
        .accounts({
          tipDistributionAccount: tdaPda,
          validatorVoteAccount: voteAccount.publicKey,
          signer: merkleRootUploadAuthority.publicKey,
        })
        .signers([merkleRootUploadAuthority])
        .rpc();

      // Second upload fails
      try {
        await program.methods
          .uploadMerkleRoot(
            Array.from(merkleRoot),
            new BN(1_000_000),
            new BN(10),
            new BN(epoch)
          )
          .accounts({
            tipDistributionAccount: tdaPda,
            validatorVoteAccount: voteAccount.publicKey,
            signer: merkleRootUploadAuthority.publicKey,
          })
          .signers([merkleRootUploadAuthority])
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        assert.include(err.message, "MerkleRootAlreadyUploaded");
      }
    });

    it("fails with non-existent TDA", async () => {
      const fakeVoteAccount = anchor.web3.Keypair.generate();
      const fakeEpoch = new BN(999);
      const merkleRoot = Buffer.alloc(32, 1); // Dummy root

      // Derive TDA PDA for non-existent account
      const [tdaPda] = anchor.web3.PublicKey.findProgramAddressSync(
        [
          Buffer.from("TIP_DISTRIBUTION_ACCOUNT"),
          fakeVoteAccount.publicKey.toBuffer(),
          fakeEpoch.toArrayLike(Buffer, "le", 8),
        ],
        program.programId
      );

      try {
        await program.methods
          .uploadMerkleRoot(
            Array.from(merkleRoot),
            new BN(1000000),
            new BN(100),
            fakeEpoch
          )
          .accounts({
            tipDistributionAccount: tdaPda,
            validatorVoteAccount: fakeVoteAccount.publicKey,
            signer: provider.wallet.publicKey,
          })
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        // Should fail because the TDA doesn't exist
        assert.include(err.message, "AccountNotInitialized");
      }
    });
  });

  describe("claim workflow", () => {
    describe("successful claims", () => {
      it("claim with valid proof (single claimant)", async () => {
        const claimant = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const claimAmount = new BN(1_000_000);

        const entries: TreeNode[] = [{ claimant: claimant.publicKey, amount: claimAmount }];

        const { tdaPda, epoch, tree, root } = await setupWithMerkleRoot(entries);

        const proof = tree.getProof(0);
        const proofNumbers = KeccakMerkleTree.proofToNumbers(proof);

        // Verify proof works locally
        assert.isTrue(
          tree.verifyProof(0, proof, root),
          "Proof should verify locally"
        );

        const [claimStatusPda] = deriveClaimStatusPda(claimant.publicKey, tdaPda);

        const claimantBalanceBefore = await provider.connection.getBalance(claimant.publicKey);

        await program.methods
          .claim(new BN(epoch), claimAmount, proofNumbers)
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda,
            claimant: claimant.publicKey,
            payer: provider.wallet.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .rpc();

        const claimantBalanceAfter = await provider.connection.getBalance(claimant.publicKey);

        // Verify claim was successful
        assert.equal(
          claimantBalanceAfter - claimantBalanceBefore,
          claimAmount.toNumber(),
          "Claimant should receive the claimed amount"
        );

        // Verify claim status
        const claimStatus = await program.account.claimStatus.fetch(claimStatusPda);
        assert.equal(
          claimStatus.claimant.toString(),
          claimant.publicKey.toString(),
          "Claim status claimant should match"
        );
        assert.equal(
          claimStatus.amount.toNumber(),
          claimAmount.toNumber(),
          "Claim amount should match"
        );

        // Verify TDA tracking
        const tda = await program.account.tipDistributionAccount.fetch(tdaPda);
        assert.equal(
          tda.merkleRoot.totalFundsClaimed.toNumber(),
          claimAmount.toNumber(),
          "Total funds claimed should be updated"
        );
        assert.equal(
          tda.merkleRoot.numNodesClaimed.toNumber(),
          1,
          "Num nodes claimed should be 1"
        );
      });

      it("claim with valid proof (multiple claimants)", async () => {
        const claimant0 = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const claimant1 = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const claimant2 = await generateAccount(0.1 * LAMPORTS_PER_SOL);

        const amount0 = new BN(1_000_000);
        const amount1 = new BN(2_000_000);
        const amount2 = new BN(3_000_000);

        const entries: TreeNode[] = [
          { claimant: claimant0.publicKey, amount: amount0 },
          { claimant: claimant1.publicKey, amount: amount1 },
          { claimant: claimant2.publicKey, amount: amount2 },
        ];

        const { tdaPda, epoch, tree, root } = await setupWithMerkleRoot(entries);

        // Claim for claimant0
        const proof0 = tree.getProof(0);
        const [claimStatusPda0] = deriveClaimStatusPda(claimant0.publicKey, tdaPda);

        assert.isTrue(
          KeccakMerkleTree.verifyClaim(claimant0.publicKey, amount0, proof0, root),
          "Static verify should work for claimant0"
        );

        const balance0Before = await provider.connection.getBalance(claimant0.publicKey);

        await program.methods
          .claim(new BN(epoch), amount0, KeccakMerkleTree.proofToNumbers(proof0))
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda0,
            claimant: claimant0.publicKey,
            payer: provider.wallet.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .rpc();

        const balance0After = await provider.connection.getBalance(claimant0.publicKey);
        assert.equal(balance0After - balance0Before, amount0.toNumber());

        // Claim for claimant1
        const proof1 = tree.getProof(1);
        const [claimStatusPda1] = deriveClaimStatusPda(claimant1.publicKey, tdaPda);

        const balance1Before = await provider.connection.getBalance(claimant1.publicKey);

        await program.methods
          .claim(new BN(epoch), amount1, KeccakMerkleTree.proofToNumbers(proof1))
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda1,
            claimant: claimant1.publicKey,
            payer: provider.wallet.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .rpc();

        const balance1After = await provider.connection.getBalance(claimant1.publicKey);
        assert.equal(balance1After - balance1Before, amount1.toNumber());

        // Verify TDA tracking after two claims
        const tda = await program.account.tipDistributionAccount.fetch(tdaPda);
        assert.equal(
          tda.merkleRoot.totalFundsClaimed.toNumber(),
          amount0.add(amount1).toNumber(),
          "Total funds claimed should reflect both claims"
        );
        assert.equal(
          tda.merkleRoot.numNodesClaimed.toNumber(),
          2,
          "Num nodes claimed should be 2"
        );
      });

      it("anyone can pay for ClaimStatus rent", async () => {
        const claimant = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const payer = await generateAccount(1 * LAMPORTS_PER_SOL);
        const claimAmount = new BN(500_000);

        const entries: TreeNode[] = [{ claimant: claimant.publicKey, amount: claimAmount }];

        const { tdaPda, epoch, tree } = await setupWithMerkleRoot(entries);

        const proof = tree.getProof(0);
        const [claimStatusPda] = deriveClaimStatusPda(claimant.publicKey, tdaPda);

        const payerBalanceBefore = await provider.connection.getBalance(payer.publicKey);

        // Payer pays for rent, but claimant receives funds
        await program.methods
          .claim(new BN(epoch), claimAmount, KeccakMerkleTree.proofToNumbers(proof))
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda,
            claimant: claimant.publicKey,
            payer: payer.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .signers([payer])
          .rpc();

        const payerBalanceAfter = await provider.connection.getBalance(payer.publicKey);

        // Payer should have paid for rent
        assert.isBelow(
          payerBalanceAfter,
          payerBalanceBefore,
          "Payer balance should decrease (rent + tx fee)"
        );

        // Verify claim status payer relationship
        const claimStatus = await program.account.claimStatus.fetch(claimStatusPda);
        assert.equal(
          claimStatus.claimant.toString(),
          claimant.publicKey.toString(),
          "Claimant should still be the actual claimant"
        );
        assert.equal(
          claimStatus.claimStatusPayer.toString(),
          payer.publicKey.toString(),
          "ClaimStatus.claim_status_payer should record the rent payer"
        );
      });
    });

    describe("double claim prevention", () => {
      it("fails when ClaimStatus PDA already exists", async () => {
        const claimant = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const claimAmount = new BN(1_000_000);

        const entries: TreeNode[] = [{ claimant: claimant.publicKey, amount: claimAmount }];

        const { tdaPda, epoch, tree } = await setupWithMerkleRoot(entries);

        const proof = tree.getProof(0);
        const [claimStatusPda] = deriveClaimStatusPda(claimant.publicKey, tdaPda);

        // First claim succeeds
        await program.methods
          .claim(new BN(epoch), claimAmount, KeccakMerkleTree.proofToNumbers(proof))
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda,
            claimant: claimant.publicKey,
            payer: provider.wallet.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .rpc();

        // Second claim fails because ClaimStatus PDA already exists
        try {
          await program.methods
            .claim(new BN(epoch), claimAmount, KeccakMerkleTree.proofToNumbers(proof))
            .accounts({
              tipDistributionAccount: tdaPda,
              claimStatus: claimStatusPda,
              claimant: claimant.publicKey,
              payer: provider.wallet.publicKey,
              systemProgram: SystemProgram.programId,
            })
            .rpc();
          assert.fail("Should have thrown an error");
        } catch (err) {
          // Account already exists - cannot init again
          assert.include(err.message, "already in use");
        }
      });
    });

    describe("invalid proof rejection", () => {
      it("fails with wrong proof path", async () => {
        const claimant0 = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const claimant1 = await generateAccount(0.1 * LAMPORTS_PER_SOL);

        const amount0 = new BN(1_000_000);
        const amount1 = new BN(2_000_000);

        const entries: TreeNode[] = [
          { claimant: claimant0.publicKey, amount: amount0 },
          { claimant: claimant1.publicKey, amount: amount1 },
        ];

        const { tdaPda, epoch, tree } = await setupWithMerkleRoot(entries);

        // Use proof for claimant1 but try to claim as claimant0
        const wrongProof = tree.getProof(1);
        const [claimStatusPda] = deriveClaimStatusPda(claimant0.publicKey, tdaPda);

        try {
          await program.methods
            .claim(new BN(epoch), amount0, KeccakMerkleTree.proofToNumbers(wrongProof))
            .accounts({
              tipDistributionAccount: tdaPda,
              claimStatus: claimStatusPda,
              claimant: claimant0.publicKey,
              payer: provider.wallet.publicKey,
              systemProgram: SystemProgram.programId,
            })
            .rpc();
          assert.fail("Should have thrown an error");
        } catch (err) {
          assert.include(err.message, "InvalidProof");
        }
      });

      it("fails with wrong amount", async () => {
        const claimant = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const correctAmount = new BN(1_000_000);
        const wrongAmount = new BN(2_000_000);

        const entries: TreeNode[] = [{ claimant: claimant.publicKey, amount: correctAmount }];

        const { tdaPda, epoch, tree } = await setupWithMerkleRoot(entries);

        const proof = tree.getProof(0);
        const [claimStatusPda] = deriveClaimStatusPda(claimant.publicKey, tdaPda);

        try {
          await program.methods
            .claim(new BN(epoch), wrongAmount, KeccakMerkleTree.proofToNumbers(proof))
            .accounts({
              tipDistributionAccount: tdaPda,
              claimStatus: claimStatusPda,
              claimant: claimant.publicKey,
              payer: provider.wallet.publicKey,
              systemProgram: SystemProgram.programId,
            })
            .rpc();
          assert.fail("Should have thrown an error");
        } catch (err) {
          assert.include(err.message, "InvalidProof");
        }
      });

      it("fails with wrong claimant", async () => {
        const realClaimant = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const fakeClaimant = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const claimAmount = new BN(1_000_000);

        const entries: TreeNode[] = [{ claimant: realClaimant.publicKey, amount: claimAmount }];

        const { tdaPda, epoch, tree } = await setupWithMerkleRoot(entries);

        const proof = tree.getProof(0);
        const [claimStatusPda] = deriveClaimStatusPda(fakeClaimant.publicKey, tdaPda);

        try {
          await program.methods
            .claim(new BN(epoch), claimAmount, KeccakMerkleTree.proofToNumbers(proof))
            .accounts({
              tipDistributionAccount: tdaPda,
              claimStatus: claimStatusPda,
              claimant: fakeClaimant.publicKey,
              payer: provider.wallet.publicKey,
              systemProgram: SystemProgram.programId,
            })
            .rpc();
          assert.fail("Should have thrown an error");
        } catch (err) {
          assert.include(err.message, "InvalidProof");
        }
      });

      it("fails with tampered proof", async () => {
        const claimant = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const claimAmount = new BN(1_000_000);

        const entries: TreeNode[] = [
          { claimant: claimant.publicKey, amount: claimAmount },
          { claimant: Keypair.generate().publicKey, amount: new BN(500_000) },
        ];

        const { tdaPda, epoch, tree } = await setupWithMerkleRoot(entries);

        const proof = tree.getProof(0);

        // Tamper with proof - change a byte
        const tamperedProof = proof.map((p, i) => {
          if (i === 0) {
            const copy = new Uint8Array(p);
            copy[0] = (copy[0] + 1) % 256;
            return copy;
          }
          return p;
        });

        const [claimStatusPda] = deriveClaimStatusPda(claimant.publicKey, tdaPda);

        try {
          await program.methods
            .claim(new BN(epoch), claimAmount, KeccakMerkleTree.proofToNumbers(tamperedProof))
            .accounts({
              tipDistributionAccount: tdaPda,
              claimStatus: claimStatusPda,
              claimant: claimant.publicKey,
              payer: provider.wallet.publicKey,
              systemProgram: SystemProgram.programId,
            })
            .rpc();
          assert.fail("Should have thrown an error");
        } catch (err) {
          assert.include(err.message, "InvalidProof");
        }
      });
    });

    describe("claim tracking", () => {
      it("tracks total_funds_claimed and num_nodes_claimed", async () => {
        const claimant0 = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const claimant1 = await generateAccount(0.1 * LAMPORTS_PER_SOL);

        const amount0 = new BN(1_000_000);
        const amount1 = new BN(2_000_000);

        const entries: TreeNode[] = [
          { claimant: claimant0.publicKey, amount: amount0 },
          { claimant: claimant1.publicKey, amount: amount1 },
        ];

        const { tdaPda, epoch, tree } = await setupWithMerkleRoot(entries);

        // Initial state
        let tda = await program.account.tipDistributionAccount.fetch(tdaPda);
        assert.equal(tda.merkleRoot.totalFundsClaimed.toNumber(), 0);
        assert.equal(tda.merkleRoot.numNodesClaimed.toNumber(), 0);

        // Claim first
        const [claimStatusPda0] = deriveClaimStatusPda(claimant0.publicKey, tdaPda);
        await program.methods
          .claim(new BN(epoch), amount0, KeccakMerkleTree.proofToNumbers(tree.getProof(0)))
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda0,
            claimant: claimant0.publicKey,
            payer: provider.wallet.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .rpc();

        tda = await program.account.tipDistributionAccount.fetch(tdaPda);
        assert.equal(
          tda.merkleRoot.totalFundsClaimed.toNumber(),
          amount0.toNumber(),
          "Should track first claim"
        );
        assert.equal(tda.merkleRoot.numNodesClaimed.toNumber(), 1);

        // Claim second
        const [claimStatusPda1] = deriveClaimStatusPda(claimant1.publicKey, tdaPda);
        await program.methods
          .claim(new BN(epoch), amount1, KeccakMerkleTree.proofToNumbers(tree.getProof(1)))
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda1,
            claimant: claimant1.publicKey,
            payer: provider.wallet.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .rpc();

        tda = await program.account.tipDistributionAccount.fetch(tdaPda);
        assert.equal(
          tda.merkleRoot.totalFundsClaimed.toNumber(),
          amount0.add(amount1).toNumber(),
          "Should track both claims"
        );
        assert.equal(tda.merkleRoot.numNodesClaimed.toNumber(), 2);
      });

      it("fails when exceeding max_total_claim", async () => {
        const claimant0 = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const claimant1 = await generateAccount(0.1 * LAMPORTS_PER_SOL);

        const amount0 = new BN(1_000_000);
        const amount1 = new BN(2_000_000);

        const entries: TreeNode[] = [
          { claimant: claimant0.publicKey, amount: amount0 },
          { claimant: claimant1.publicKey, amount: amount1 },
        ];

        const { validatorIdentity, voteAccount } = await createValidatorAndVoteAccount();
        const merkleRootUploadAuthority = await generateAccount(1 * LAMPORTS_PER_SOL);

        const { tdaPda, epoch } = await initializeTDA(
          validatorIdentity,
          voteAccount,
          merkleRootUploadAuthority.publicKey
        );

        // Fund TDA
        const totalAmount = amount0.add(amount1);
        const airdropSig = await provider.connection.requestAirdrop(
          tdaPda,
          totalAmount.toNumber() + LAMPORTS_PER_SOL
        );
        await provider.connection.confirmTransaction(airdropSig, "confirmed");

        const tree = new KeccakMerkleTree(entries);
        const root = tree.getRoot();

        // Upload merkle root with max_total_claim less than total
        const maxTotalClaim = new BN(1_500_000); // Less than amount0 + amount1

        await program.methods
          .uploadMerkleRoot(
            Array.from(root) as number[],
            maxTotalClaim,
            new BN(entries.length),
            new BN(epoch)
          )
          .accounts({
            tipDistributionAccount: tdaPda,
            validatorVoteAccount: voteAccount.publicKey,
            signer: merkleRootUploadAuthority.publicKey,
          })
          .signers([merkleRootUploadAuthority])
          .rpc();

        // First claim succeeds
        const [claimStatusPda0] = deriveClaimStatusPda(claimant0.publicKey, tdaPda);
        await program.methods
          .claim(new BN(epoch), amount0, KeccakMerkleTree.proofToNumbers(tree.getProof(0)))
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda0,
            claimant: claimant0.publicKey,
            payer: provider.wallet.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .rpc();

        // Second claim fails - would exceed max_total_claim
        const [claimStatusPda1] = deriveClaimStatusPda(claimant1.publicKey, tdaPda);
        try {
          await program.methods
            .claim(new BN(epoch), amount1, KeccakMerkleTree.proofToNumbers(tree.getProof(1)))
            .accounts({
              tipDistributionAccount: tdaPda,
              claimStatus: claimStatusPda1,
              claimant: claimant1.publicKey,
              payer: provider.wallet.publicKey,
              systemProgram: SystemProgram.programId,
            })
            .rpc();
          assert.fail("Should have thrown an error");
        } catch (err) {
          assert.include(err.message, "ExceedsMaxClaim");
        }
      });

      it("fails when exceeding max_num_nodes", async () => {
        const claimant0 = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const claimant1 = await generateAccount(0.1 * LAMPORTS_PER_SOL);

        const amount0 = new BN(1_000_000);
        const amount1 = new BN(2_000_000);

        const entries: TreeNode[] = [
          { claimant: claimant0.publicKey, amount: amount0 },
          { claimant: claimant1.publicKey, amount: amount1 },
        ];

        const { validatorIdentity, voteAccount } = await createValidatorAndVoteAccount();
        const merkleRootUploadAuthority = await generateAccount(1 * LAMPORTS_PER_SOL);

        const { tdaPda, epoch } = await initializeTDA(
          validatorIdentity,
          voteAccount,
          merkleRootUploadAuthority.publicKey
        );

        // Fund TDA
        const totalAmount = amount0.add(amount1);
        const airdropSig = await provider.connection.requestAirdrop(
          tdaPda,
          totalAmount.toNumber() + LAMPORTS_PER_SOL
        );
        await provider.connection.confirmTransaction(airdropSig, "confirmed");

        const tree = new KeccakMerkleTree(entries);
        const root = tree.getRoot();

        // Upload merkle root with max_num_nodes = 1 (less than 2 entries)
        await program.methods
          .uploadMerkleRoot(
            Array.from(root) as number[],
            totalAmount,
            new BN(1), // Only allow 1 claim
            new BN(epoch)
          )
          .accounts({
            tipDistributionAccount: tdaPda,
            validatorVoteAccount: voteAccount.publicKey,
            signer: merkleRootUploadAuthority.publicKey,
          })
          .signers([merkleRootUploadAuthority])
          .rpc();

        // First claim succeeds
        const [claimStatusPda0] = deriveClaimStatusPda(claimant0.publicKey, tdaPda);
        await program.methods
          .claim(new BN(epoch), amount0, KeccakMerkleTree.proofToNumbers(tree.getProof(0)))
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda0,
            claimant: claimant0.publicKey,
            payer: provider.wallet.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .rpc();

        // Second claim fails - would exceed max_num_nodes
        const [claimStatusPda1] = deriveClaimStatusPda(claimant1.publicKey, tdaPda);
        try {
          await program.methods
            .claim(new BN(epoch), amount1, KeccakMerkleTree.proofToNumbers(tree.getProof(1)))
            .accounts({
              tipDistributionAccount: tdaPda,
              claimStatus: claimStatusPda1,
              claimant: claimant1.publicKey,
              payer: provider.wallet.publicKey,
              systemProgram: SystemProgram.programId,
            })
            .rpc();
          assert.fail("Should have thrown an error");
        } catch (err) {
          assert.include(err.message, "ExceedsMaxNumNodes");
        }
      });
    });

    describe("rent exemption", () => {
      // Funds the TDA with exactly `fund` lamports on top of its rent-exempt
      // minimum, uploads a single-claimant root with max_total_claim == claim,
      // and returns everything needed to attempt the claim.
      async function setupUnderfunded(claimAmount: BN, fund: number) {
        const claimant = await generateAccount(0.1 * LAMPORTS_PER_SOL);
        const entries: TreeNode[] = [{ claimant: claimant.publicKey, amount: claimAmount }];

        const { validatorIdentity, voteAccount } = await createValidatorAndVoteAccount();
        const merkleRootUploadAuthority = await generateAccount(1 * LAMPORTS_PER_SOL);

        const { tdaPda, epoch } = await initializeTDA(
          validatorIdentity,
          voteAccount,
          merkleRootUploadAuthority.publicKey
        );

        // After init the TDA holds exactly its rent-exempt minimum.
        const rentExemptMin = await provider.connection.getBalance(tdaPda);

        if (fund > 0) {
          const airdropSig = await provider.connection.requestAirdrop(tdaPda, fund);
          await provider.connection.confirmTransaction(airdropSig, "confirmed");
        }

        const tree = new KeccakMerkleTree(entries);
        const root = tree.getRoot();

        // max_total_claim == claim so the ExceedsMaxClaim check passes and we
        // exercise the rent floor specifically.
        await program.methods
          .uploadMerkleRoot(
            Array.from(root) as number[],
            claimAmount,
            new BN(entries.length),
            new BN(epoch)
          )
          .accounts({
            tipDistributionAccount: tdaPda,
            validatorVoteAccount: voteAccount.publicKey,
            signer: merkleRootUploadAuthority.publicKey,
          })
          .signers([merkleRootUploadAuthority])
          .rpc();

        const [claimStatusPda] = deriveClaimStatusPda(claimant.publicKey, tdaPda);

        return { claimant, tdaPda, epoch, tree, claimStatusPda, rentExemptMin };
      }

      it("fails when a claim would drain the TDA below its rent-exempt minimum", async () => {
        const claimAmount = new BN(1_000_000);

        // One lamport short of the claim: the transfer would leave the TDA at
        // (rent - 1), below the floor, without underflowing.
        const { claimant, tdaPda, epoch, tree, claimStatusPda, rentExemptMin } =
          await setupUnderfunded(claimAmount, claimAmount.toNumber() - 1);

        try {
          await program.methods
            .claim(new BN(epoch), claimAmount, KeccakMerkleTree.proofToNumbers(tree.getProof(0)))
            .accounts({
              tipDistributionAccount: tdaPda,
              claimStatus: claimStatusPda,
              claimant: claimant.publicKey,
              payer: provider.wallet.publicKey,
              systemProgram: SystemProgram.programId,
            })
            .rpc();
          assert.fail("Should have thrown an error");
        } catch (err) {
          assert.include(err.message, "InsufficientFunds");
        }

        // The failed claim must be a no-op: balance unchanged, nothing tracked.
        const tdaBalance = await provider.connection.getBalance(tdaPda);
        assert.equal(
          tdaBalance,
          rentExemptMin + claimAmount.toNumber() - 1,
          "TDA balance should be unchanged after the failed claim"
        );
        const tda = await program.account.tipDistributionAccount.fetch(tdaPda);
        assert.equal(tda.merkleRoot.totalFundsClaimed.toNumber(), 0);
        assert.equal(tda.merkleRoot.numNodesClaimed.toNumber(), 0);
      });

      it("succeeds when the claim leaves exactly the rent-exempt minimum", async () => {
        const claimAmount = new BN(1_000_000);

        // Funded with exactly the claim amount: the transfer leaves the TDA at
        // precisely the rent floor, which is allowed (the check is inclusive).
        const { claimant, tdaPda, epoch, tree, claimStatusPda, rentExemptMin } =
          await setupUnderfunded(claimAmount, claimAmount.toNumber());

        const claimantBalanceBefore = await provider.connection.getBalance(claimant.publicKey);

        await program.methods
          .claim(new BN(epoch), claimAmount, KeccakMerkleTree.proofToNumbers(tree.getProof(0)))
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda,
            claimant: claimant.publicKey,
            payer: provider.wallet.publicKey,
            systemProgram: SystemProgram.programId,
          })
          .rpc();

        const claimantBalanceAfter = await provider.connection.getBalance(claimant.publicKey);
        assert.equal(
          claimantBalanceAfter - claimantBalanceBefore,
          claimAmount.toNumber(),
          "Claimant should receive the full claim"
        );

        // TDA drained down to exactly its rent-exempt minimum.
        const tdaBalance = await provider.connection.getBalance(tdaPda);
        assert.equal(
          tdaBalance,
          rentExemptMin,
          "TDA should retain exactly its rent-exempt minimum"
        );
      });
    });

    describe("merkle root requirements", () => {
      it("fails when no merkle root uploaded", async () => {
        const { validatorIdentity, voteAccount } = await createValidatorAndVoteAccount();
        const merkleRootUploadAuthority = await generateAccount(1 * LAMPORTS_PER_SOL);
        const claimant = await generateAccount(0.1 * LAMPORTS_PER_SOL);

        const { tdaPda, epoch } = await initializeTDA(
          validatorIdentity,
          voteAccount,
          merkleRootUploadAuthority.publicKey
        );

        const [claimStatusPda] = deriveClaimStatusPda(claimant.publicKey, tdaPda);
        const fakeProof: number[][] = [];

        try {
          await program.methods
            .claim(new BN(epoch), new BN(1_000_000), fakeProof)
            .accounts({
              tipDistributionAccount: tdaPda,
              claimStatus: claimStatusPda,
              claimant: claimant.publicKey,
              payer: provider.wallet.publicKey,
              systemProgram: SystemProgram.programId,
            })
            .rpc();
          assert.fail("Should have thrown an error");
        } catch (err) {
          assert.include(err.message, "MerkleRootNotUploaded");
        }
      });
    });
  });

  describe("claim - error conditions", () => {
    it("fails with non-existent TDA", async () => {
      const fakeVoteAccount = anchor.web3.Keypair.generate();
      const fakeEpoch = new BN(999);
      const claimant = anchor.web3.Keypair.generate();
      const proof: number[][] = [];

      // Derive TDA PDA for non-existent account
      const [tdaPda] = anchor.web3.PublicKey.findProgramAddressSync(
        [
          Buffer.from("TIP_DISTRIBUTION_ACCOUNT"),
          fakeVoteAccount.publicKey.toBuffer(),
          fakeEpoch.toArrayLike(Buffer, "le", 8),
        ],
        program.programId
      );

      // Derive ClaimStatus PDA
      const [claimStatusPda] = anchor.web3.PublicKey.findProgramAddressSync(
        [Buffer.from("CLAIM_STATUS"), claimant.publicKey.toBuffer(), tdaPda.toBuffer()],
        program.programId
      );

      try {
        await program.methods
          .claim(fakeEpoch, new BN(1000), proof)
          .accounts({
            tipDistributionAccount: tdaPda,
            claimStatus: claimStatusPda,
            claimant: claimant.publicKey,
            payer: provider.wallet.publicKey,
            systemProgram: anchor.web3.SystemProgram.programId,
          })
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        // Should fail because the TDA doesn't exist
        assert.include(err.message, "AccountNotInitialized");
      }
    });
  });

  describe("close_claim_status", () => {
    // Note: Full testing requires a valid ClaimStatus account whose snapshotted
    // `expires_at` epoch has elapsed. These tests verify error conditions.

    it("fails with non-existent ClaimStatus", async () => {
      const fakeVoteAccount = anchor.web3.Keypair.generate();
      const fakeEpoch = new BN(999);
      const claimant = anchor.web3.Keypair.generate();

      // Derive a TDA PDA only to seed the ClaimStatus PDA derivation — the TDA
      // itself is no longer an account of `closeClaimStatus`.
      const [tdaPda] = anchor.web3.PublicKey.findProgramAddressSync(
        [
          Buffer.from("TIP_DISTRIBUTION_ACCOUNT"),
          fakeVoteAccount.publicKey.toBuffer(),
          fakeEpoch.toArrayLike(Buffer, "le", 8),
        ],
        program.programId
      );

      const [claimStatusPda] = anchor.web3.PublicKey.findProgramAddressSync(
        [Buffer.from("CLAIM_STATUS"), claimant.publicKey.toBuffer(), tdaPda.toBuffer()],
        program.programId
      );

      try {
        await program.methods
          .closeClaimStatus(fakeEpoch)
          .accounts({
            claimStatus: claimStatusPda,
            claimStatusPayer: claimant.publicKey,
            signer: provider.wallet.publicKey,
          })
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        // Should fail because the ClaimStatus account doesn't exist.
        assert.include(err.message, "AccountNotInitialized");
      }
    });
  });

  describe("close_tip_distribution_account", () => {
    // Note: Full testing of TDA closing requires creating a TDA first,
    // which needs a real validator environment. These tests verify
    // error conditions.

    it("fails with non-existent TDA", async () => {
      const fakeVoteAccount = anchor.web3.Keypair.generate();
      const fakeEpoch = new BN(999);
      const currentConfig = await program.account.config.fetch(configPda);

      // Derive TDA PDA for non-existent account
      const [tdaPda] = anchor.web3.PublicKey.findProgramAddressSync(
        [
          Buffer.from("TIP_DISTRIBUTION_ACCOUNT"),
          fakeVoteAccount.publicKey.toBuffer(),
          fakeEpoch.toArrayLike(Buffer, "le", 8),
        ],
        program.programId
      );

      try {
        await program.methods
          .closeTipDistributionAccount(fakeEpoch)
          .accounts({
            config: configPda,
            expiredFundsAccount: currentConfig.expiredFundsAccount,
            tipDistributionAccount: tdaPda,
            validatorVoteAccount: fakeVoteAccount.publicKey,
            signer: provider.wallet.publicKey,
          })
          .rpc();
        assert.fail("Should have thrown an error");
      } catch (err) {
        // Should fail because the TDA doesn't exist
        assert.include(err.message, "AccountNotInitialized");
      }
    });
  });
});
