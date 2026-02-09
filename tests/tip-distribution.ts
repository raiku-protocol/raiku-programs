import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { TipDistribution } from "../target/types/tip_distribution";
import { assert } from "chai";

describe("tip-distribution", () => {
  anchor.setProvider(anchor.AnchorProvider.env());

  const program = anchor.workspace.tipDistribution as Program<TipDistribution>;
  const provider = anchor.AnchorProvider.env();

  let configPda: anchor.web3.PublicKey;
  let configBump: number;
  let authority: anchor.web3.Keypair;
  let expiredFundsAccount: anchor.web3.Keypair;

  before(async () => {
    // Derive the config PDA
    [configPda, configBump] = anchor.web3.PublicKey.findProgramAddressSync(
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
      const numEpochsValid = new anchor.BN(3);
      const maxValidatorCommissionBps = 1000; // 10%

      await program.methods
        .initialize(
          authority.publicKey,
          expiredFundsAccount.publicKey,
          numEpochsValid,
          maxValidatorCommissionBps,
          configBump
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
      assert.equal(config.bump, configBump, "Bump should match");
    });

    it("fails to initialize twice", async () => {
      const numEpochsValid = new anchor.BN(3);
      const maxValidatorCommissionBps = 1000;

      try {
        await program.methods
          .initialize(
            authority.publicKey,
            expiredFundsAccount.publicKey,
            numEpochsValid,
            maxValidatorCommissionBps,
            configBump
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
      const newNumEpochsValid = new anchor.BN(5);
      const newMaxValidatorCommissionBps = 2000; // 20%

      // Fetch current config to get bump
      const currentConfig = await program.account.config.fetch(configPda);

      await program.methods
        .updateConfig({
          authority: authority.publicKey,
          expiredFundsAccount: newExpiredFundsAccount.publicKey,
          numEpochsValid: newNumEpochsValid,
          maxValidatorCommissionBps: newMaxValidatorCommissionBps,
          bump: currentConfig.bump,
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
            bump: currentConfig.bump,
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
            numEpochsValid: new anchor.BN(0), // Invalid: must be > 0
            maxValidatorCommissionBps: currentConfig.maxValidatorCommissionBps,
            bump: currentConfig.bump,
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
            numEpochsValid: new anchor.BN(11), // Invalid: must be <= 10
            maxValidatorCommissionBps: currentConfig.maxValidatorCommissionBps,
            bump: currentConfig.bump,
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
            bump: currentConfig.bump,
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
          bump: currentConfig.bump,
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
            bump: currentConfig.bump,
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
          numEpochsValid: new anchor.BN(7),
          maxValidatorCommissionBps: currentConfig.maxValidatorCommissionBps,
          bump: currentConfig.bump,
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
});
