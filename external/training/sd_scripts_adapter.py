"""
KIREA Studio — sd-scripts Subprocess Adapter
Bridges Kirea TrainingManager with kohya-ss/sd-scripts for SDXL / Illustrious / Pony / Anima LoRA training.
Emits real-time JSON-lines telemetry matching Kirea Studio IPC event contracts.
"""

import argparse
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import time


def parse_args():
    parser = argparse.ArgumentParser(description="Kirea Studio sd-scripts Adapter")
    parser.add_argument("--dataset_dir", required=True, help="Directory containing images and captions")
    parser.add_argument("--output_dir", required=True, help="Output directory for trained LoRA")
    parser.add_argument("--output_name", required=True, help="Output safetensors filename (without extension)")
    parser.add_argument("--base_model_path", required=True, help="Path to base SDXL checkpoint (.safetensors)")
    parser.add_argument("--trigger_token", required=True, help="Trigger token for character")
    parser.add_argument("--base_model_family", default="illustrious", choices=["sdxl", "illustrious", "pony", "anima"], help="Base model architecture")
    parser.add_argument("--rank", type=int, default=16, help="LoRA rank dimension")
    parser.add_argument("--alpha", type=int, default=16, help="LoRA alpha scaling factor")
    parser.add_argument("--learning_rate", type=float, default=1e-4, help="Learning rate")
    parser.add_argument("--epochs", type=int, default=10, help="Number of epochs")
    parser.add_argument("--batch_size", type=int, default=1, help="Batch size")
    parser.add_argument("--resolution", type=int, default=1024, help="Square resolution")
    parser.add_argument("--precision", default="fp16", choices=["fp16", "bf16", "fp32"], help="Precision")
    parser.add_argument("--gradient_accumulation_steps", type=int, default=1, help="Optimizer gradient accumulation steps")
    parser.add_argument("--gradient_checkpointing", choices=["true", "false"], default="true", help="Enable gradient checkpointing")
    parser.add_argument("--save_every_n_epochs", type=int, default=0, help="Checkpoint frequency")
    parser.add_argument("--repeats", type=int, default=4, help="Number of repeats per image in subset")
    parser.add_argument("--network_weights", default=None, help="Optional LoRA safetensors checkpoint path to resume/continue training")
    parser.add_argument("--network_train_unet_only", action="store_true", default=True, help="Train only UNet LoRA")
    # Anima & baseline extensions
    parser.add_argument("--sd_scripts_dir", default=None, help="Optional explicit directory containing train script")
    parser.add_argument("--qwen3_path", default=None, help="Path to qwen_3_06b_base.safetensors (required for Anima)")
    parser.add_argument("--vae_path", default=None, help="Path to qwen_image_vae.safetensors (required for Anima)")
    parser.add_argument("--train_llm_adapter", choices=["true", "false"], default="true", help="Train Anima llm_adapter blocks")
    parser.add_argument("--llm_adapter_lr", type=float, default=5e-5, help="Learning rate for Anima llm_adapter blocks")
    parser.add_argument("--timestep_sampling", default="sigmoid", choices=["sigmoid", "uniform", "shift"], help="Anima timestep sampling mode")
    parser.add_argument("--discrete_flow_shift", type=float, default=1.0, help="Anima discrete flow shift")
    parser.add_argument("--optimizer_type", default="AdamW8bit", choices=["AdamW8bit", "AdamW", "Adafactor"], help="Optimizer type")
    parser.add_argument("--lr_scheduler", default="cosine", choices=["cosine", "constant", "constant_with_warmup"], help="LR scheduler")
    parser.add_argument("--lr_warmup_steps", type=int, default=40, help="LR warmup steps")
    parser.add_argument("--blocks_to_swap", type=int, default=0, help="Number of DiT blocks to swap to CPU for lower VRAM")
    parser.add_argument("--resume_state", default=None, help="Optional sd-scripts saved state directory for exact pause/resume")
    parser.add_argument("--sample_prompt", default="", help="Optional prompt for epoch checkpoint preview renders")
    return parser.parse_args()


def emit_json(payload: dict):
    print(json.dumps(payload), flush=True)


child_proc = None

def handle_sigterm(signum, frame):
    global child_proc
    sys.stderr.write(f"[ADAPTER] Signal {signum} received. Terminating sd-scripts child process...\n")
    if child_proc:
        try:
            child_proc.terminate()
            child_proc.wait(timeout=5)
        except Exception:
            try:
                child_proc.kill()
            except Exception:
                pass
    emit_json({"type": "cancelled", "message": "Training cancelled by user."})
    sys.exit(0)

signal.signal(signal.SIGTERM, handle_sigterm)
signal.signal(signal.SIGINT, handle_sigterm)


def create_dataset_config(
    dataset_dir: str,
    resolution: int,
    batch_size: int,
    repeats: int = 4,
    base_model_family: str = "illustrious",
) -> str:
    """
    Creates a temporary TOML dataset config for kohya-ss sd-scripts.
    """
    abs_dataset_dir = os.path.abspath(dataset_dir).replace("\\", "/")
    if base_model_family == "anima":
        # IMPORTANT: shuffle_caption MUST be false when --cache_text_encoder_outputs is enabled
        # (anima_train_network.py raises AssertionError otherwise).
        config_content = f"""[general]
shuffle_caption = false
caption_extension = ".txt"
keep_tokens = 1
caption_dropout_rate = 0.05

[[datasets]]
resolution = [{resolution}, {resolution}]
batch_size = {batch_size}
enable_bucket = true
bucket_no_upscale = true
min_bucket_reso = 512
max_bucket_reso = 1536
bucket_reso_steps = 16

  [[datasets.subsets]]
  image_dir = "{abs_dataset_dir}"
  num_repeats = {repeats}
"""
    else:
        config_content = f"""[general]
enable_bucket = true

[[datasets]]
resolution = [{resolution}, {resolution}]
batch_size = {batch_size}

  [[datasets.subsets]]
  image_dir = '''{os.path.abspath(dataset_dir)}'''
  num_repeats = {repeats}
  caption_extension = ".txt"
"""
    fd, path = tempfile.mkstemp(prefix="kirea_dataset_", suffix=".toml")
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        f.write(config_content)
    return path


def create_sample_prompts_file(sample_prompt: str, base_model_family: str) -> str:
    """
    Writes a temporary sample prompt file for in-training checkpoint preview renders.
    """
    clean_prompt = " ".join(sample_prompt.replace("\r", " ").replace("\n", " ").split())
    cfg = 4.0 if base_model_family == "anima" else 5.5
    steps = 24
    neg = "worst quality, low quality, blurry" if base_model_family == "anima" else "lowres, blurry, worst quality"
    prompt_line = f"{clean_prompt} --n {neg} --w 896 --h 1152 --d 42 --s {steps} --l {cfg}\n"
    fd, path = tempfile.mkstemp(prefix="kirea_sample_prompts_", suffix=".txt")
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        f.write(prompt_line)
    return path


def resolve_train_script(args) -> str | None:
    is_anima = args.base_model_family == "anima"
    target_script = "anima_train_network.py" if is_anima else "sdxl_train_network.py"
    candidates: list[str] = []
    if getattr(args, "sd_scripts_dir", None):
        candidates.append(os.path.join(args.sd_scripts_dir, target_script))
    if is_anima:
        env_dir = os.environ.get("KIREA_ANIMA_SD_SCRIPTS_DIR")
        if env_dir:
            candidates.append(os.path.join(env_dir, target_script))
        appdata = os.environ.get("APPDATA")
        if appdata:
            candidates.append(
                os.path.join(appdata, "ai-image-studio-desktop", "training", "anima-sd-scripts", target_script)
            )
    candidates.extend([
        os.path.join(os.path.dirname(__file__), "..", "sd-scripts", target_script),
        os.path.join(os.getcwd(), "external", "sd-scripts", target_script),
        os.path.join(os.path.dirname(__file__), "sd-scripts", target_script),
    ])
    for cand in candidates:
        abs_cand = os.path.abspath(cand)
        if os.path.exists(abs_cand):
            return abs_cand
    return None


def validate_output_paths(args):
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,128}", args.output_name):
        raise ValueError("output_name must be a safe filename without path separators")
    output_dir = os.path.realpath(os.path.abspath(args.output_dir))
    output_path = os.path.realpath(os.path.join(output_dir, f"{args.output_name}.safetensors"))
    try:
        contained = os.path.commonpath([output_dir, output_path]) == output_dir
    except ValueError:
        contained = False
    if not contained:
        raise ValueError("output_path resolves outside output_dir")
    return output_dir, output_path


def build_command(args, train_script: str, dataset_toml: str, sample_prompts_path: str | None = None):
    resume_state = getattr(args, "resume_state", None)
    if args.base_model_family == "anima":
        cmd = [
            sys.executable,
            train_script,
            f"--pretrained_model_name_or_path={args.base_model_path}",
            f"--qwen3={os.path.abspath(args.qwen3_path)}",
            f"--vae={os.path.abspath(args.vae_path)}",
            "--qwen_image_vae_2d",
            "--vae_chunk_size=32",
            "--vae_disable_cache",
            f"--dataset_config={dataset_toml}",
            f"--output_dir={args.output_dir}",
            f"--output_name={args.output_name}",
            "--network_module=networks.lora_anima",
            f"--network_dim={args.rank}",
            f"--network_alpha={args.alpha}",
            f"--learning_rate={args.learning_rate}",
            f"--optimizer_type={args.optimizer_type}",
            f"--lr_scheduler={args.lr_scheduler}",
            f"--lr_warmup_steps={args.lr_warmup_steps}",
            f"--max_train_epochs={args.epochs}",
            f"--gradient_accumulation_steps={args.gradient_accumulation_steps}",
            f"--mixed_precision={args.precision}",
            f"--save_precision={args.precision}",
            "--save_model_as=safetensors",
            f"--timestep_sampling={args.timestep_sampling}",
            f"--discrete_flow_shift={args.discrete_flow_shift}",
            "--sdpa",
            "--network_train_unet_only",
            "--cache_latents",
            "--cache_latents_to_disk",
            "--cache_text_encoder_outputs",
            "--cache_text_encoder_outputs_to_disk",
            "--max_data_loader_n_workers=2",
            "--persistent_data_loader_workers",
            "--seed=42",
        ]
        if args.train_llm_adapter == "true":
            cmd.extend([
                "--network_args",
                "train_llm_adapter=True",
                f"network_reg_lrs=.*llm_adapter.*={args.llm_adapter_lr}",
            ])
        if args.gradient_checkpointing == "true":
            cmd.append("--gradient_checkpointing")
        if args.blocks_to_swap and args.blocks_to_swap > 0:
            cmd.append(f"--blocks_to_swap={args.blocks_to_swap}")
        if args.save_every_n_epochs > 0:
            cmd.append(f"--save_every_n_epochs={args.save_every_n_epochs}")
            cmd.append("--save_state")
            cmd.append("--save_last_n_epochs_state=1")
        if resume_state and os.path.isdir(resume_state):
            cmd.append(f"--resume={os.path.abspath(resume_state)}")
        elif args.network_weights:
            cmd.append(f"--network_weights={os.path.abspath(args.network_weights)}")
        if sample_prompts_path and args.save_every_n_epochs > 0:
            cmd.extend([
                f"--sample_prompts={sample_prompts_path}",
                f"--sample_every_n_epochs={args.save_every_n_epochs}",
                "--sample_sampler=euler",
            ])
        return cmd

    cmd = [
        sys.executable,
        train_script,
        f"--pretrained_model_name_or_path={args.base_model_path}",
        f"--dataset_config={dataset_toml}",
        f"--output_dir={args.output_dir}",
        f"--output_name={args.output_name}",
        "--network_module=networks.lora",
        f"--network_dim={args.rank}",
        f"--network_alpha={args.alpha}",
        f"--learning_rate={args.learning_rate}",
        f"--max_train_epochs={args.epochs}",
        f"--gradient_accumulation_steps={args.gradient_accumulation_steps}",
        f"--mixed_precision={args.precision}",
        f"--save_precision={args.precision}",
        "--save_model_as=safetensors",
        "--sdpa",
        "--cache_latents",
        "--cache_latents_to_disk",
        "--cache_text_encoder_outputs",
        "--cache_text_encoder_outputs_to_disk",
    ]
    if args.gradient_checkpointing == "true":
        cmd.append("--gradient_checkpointing")
    if args.network_train_unet_only:
        cmd.append("--network_train_unet_only")
    if args.save_every_n_epochs > 0:
        cmd.append(f"--save_every_n_epochs={args.save_every_n_epochs}")
        cmd.append("--save_state")
        cmd.append("--save_last_n_epochs_state=1")
    if resume_state and os.path.isdir(resume_state):
        cmd.append(f"--resume={os.path.abspath(resume_state)}")
    elif args.network_weights:
        cmd.append(f"--network_weights={os.path.abspath(args.network_weights)}")
    if sample_prompts_path and args.save_every_n_epochs > 0:
        cmd.extend([
            f"--sample_prompts={sample_prompts_path}",
            f"--sample_every_n_epochs={args.save_every_n_epochs}",
            "--sample_sampler=euler",
        ])
    return cmd


def main():
    global child_proc
    args = parse_args()
    start_time = time.time()

    emit_json({
        "type": "started",
        "status": "initializing",
        "config": {
            "rank": args.rank,
            "alpha": args.alpha,
            "epochs": args.epochs,
            "learning_rate": args.learning_rate,
            "precision": args.precision,
            "resolution": args.resolution,
            "base_model": os.path.basename(args.base_model_path),
            "trigger_token": args.trigger_token,
            "backend": "kohya_sd_scripts"
        }
    })

    # Normalize paths to absolute to prevent cwd mismatches with child process
    args.base_model_path = os.path.abspath(args.base_model_path)
    args.dataset_dir = os.path.abspath(args.dataset_dir)
    try:
        args.output_dir, output_safetensors = validate_output_paths(args)
    except ValueError as err:
        sys.stderr.write(f"[ERROR] {err}\n")
        emit_json({"type": "failed", "error": str(err)})
        sys.exit(2)

    # Validate paths
    if not os.path.exists(args.base_model_path):
        err_msg = f"Base checkpoint not found: {args.base_model_path}"
        sys.stderr.write(f"[ERROR] {err_msg}\n")
        emit_json({"type": "failed", "error": err_msg})
        sys.exit(1)

    if not os.path.exists(args.dataset_dir):
        err_msg = f"Dataset directory not found: {args.dataset_dir}"
        sys.stderr.write(f"[ERROR] {err_msg}\n")
        emit_json({"type": "failed", "error": err_msg})
        sys.exit(1)

    if args.network_weights:
        args.network_weights = os.path.abspath(args.network_weights)
        if not os.path.isfile(args.network_weights) or not args.network_weights.lower().endswith(".safetensors"):
            err_msg = f"Resume checkpoint not found or invalid: {args.network_weights}"
            sys.stderr.write(f"[ERROR] {err_msg}\n")
            emit_json({"type": "failed", "error": err_msg})
            sys.exit(1)

    if args.base_model_family == "anima":
        if not args.qwen3_path or not os.path.isfile(args.qwen3_path):
            err_msg = f"Anima Qwen3 text encoder not found: {args.qwen3_path}"
            sys.stderr.write(f"[ERROR] {err_msg}\n")
            emit_json({"type": "failed", "error": err_msg})
            sys.exit(1)
        if not args.vae_path or not os.path.isfile(args.vae_path):
            err_msg = f"Anima Qwen-Image VAE not found: {args.vae_path}"
            sys.stderr.write(f"[ERROR] {err_msg}\n")
            emit_json({"type": "failed", "error": err_msg})
            sys.exit(1)

    os.makedirs(args.output_dir, exist_ok=True)

    train_script = resolve_train_script(args)
    if not train_script:
        expected = "anima_train_network.py" if args.base_model_family == "anima" else "sdxl_train_network.py"
        err_msg = f"{expected} not found in sd-scripts directory"
        sys.stderr.write(f"[ERROR] {err_msg}\n")
        emit_json({"type": "failed", "error": err_msg})
        sys.exit(2)

    sd_scripts_dir = os.path.dirname(train_script)

    dataset_toml = create_dataset_config(
        args.dataset_dir,
        args.resolution,
        args.batch_size,
        args.repeats,
        args.base_model_family,
    )
    sample_prompts_path = None
    if args.sample_prompt and args.sample_prompt.strip() and args.save_every_n_epochs > 0:
        sample_prompts_path = create_sample_prompts_file(args.sample_prompt, args.base_model_family)

    # Build command line for train_network.py
    cmd = build_command(args, train_script, dataset_toml, sample_prompts_path)

    sys.stderr.write(f"[ADAPTER] Spawning: {' '.join(cmd)}\n")

    # Set PYTHONPATH and UTF-8 stdio so sd-scripts finds its modules and never crashes on cp1252 warnings
    env = os.environ.copy()
    current_pythonpath = env.get("PYTHONPATH", "")
    env["PYTHONPATH"] = f"{sd_scripts_dir}{os.pathsep}{current_pythonpath}"
    env["PYTHONUNBUFFERED"] = "1"
    env["PYTHONUTF8"] = "1"
    env["PYTHONIOENCODING"] = "utf-8"

    last_step = 0
    total_steps = 1
    current_epoch = 1
    last_loss = 0.0
    last_step_time = time.time()

    # Regex patterns for progress parsing
    # e.g.: steps:  10%|█         | 10/100 [00:15<02:18,  1.54s/it, loss=0.124, lr=1e-4]
    # or:   steps:  14%|█▍        | 168/1176 [09:36<57:36, 3.43s/it, avr_loss=0.0659]
    # or: epoch 1/10
    step_pattern = re.compile(r"(\d+)/(\d+)\s+\[.*?(?:avr_)?loss=([0-9.]+)")
    epoch_pattern = re.compile(r"epoch\s+(\d+)/(\d+)", re.I)
    checkpoint_pattern = re.compile(r"saving checkpoint.*?(?::|to)\s+([^\s]+\.safetensors)", re.I)

    try:
        child_proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
            env=env,
            cwd=sd_scripts_dir
        )

        emit_json({
            "type": "started",
            "status": "ready",
            "backend": "kohya_sd_scripts"
        })

        # Read stderr and stdout simultaneously
        # Note: tqdm writes to stderr by default!
        import threading

        def stream_reader(pipe, is_stderr=False):
            nonlocal last_step, total_steps, current_epoch, last_loss, last_step_time
            for raw_line in iter(pipe.readline, ""):
                line = raw_line.strip()
                if not line:
                    continue

                # Echo diagnostic output to stderr for TrainingManager logger
                sys.stderr.write(f"[SD-SCRIPTS] {line}\n")
                sys.stderr.flush()

                # Check for epoch transitions
                ep_match = epoch_pattern.search(line)
                if ep_match:
                    current_epoch = int(ep_match.group(1))
                    total_ep = int(ep_match.group(2))
                    emit_json({
                        "type": "epoch_started",
                        "epoch": current_epoch,
                        "total_epochs": total_ep,
                        "step": last_step,
                        "total_steps": total_steps
                    })

                # Check for step progress
                step_match = step_pattern.search(line)
                if step_match:
                    step = int(step_match.group(1))
                    tot = int(step_match.group(2))
                    loss = float(step_match.group(3))
                    total_steps = tot
                    last_step = step
                    last_loss = loss
                    now = time.time()
                    elapsed_ms = max(10, int((now - last_step_time) * 1000))
                    last_step_time = now

                    emit_json({
                        "type": "step",
                        "step": step,
                        "total_steps": tot,
                        "epoch": current_epoch,
                        "total_epochs": args.epochs,
                        "loss": round(loss, 6),
                        "learning_rate": args.learning_rate,
                        "elapsed_ms": elapsed_ms
                    })

                # Check for checkpoint saving
                ckpt_match = checkpoint_pattern.search(line)
                if ckpt_match:
                    ckpt_file = ckpt_match.group(1)
                    emit_json({
                        "type": "checkpoint_saved",
                        "path": ckpt_file,
                        "step": last_step
                    })

        t_out = threading.Thread(target=stream_reader, args=(child_proc.stdout, False), daemon=True)
        t_err = threading.Thread(target=stream_reader, args=(child_proc.stderr, True), daemon=True)
        t_out.start()
        t_err.start()

        return_code = child_proc.wait()
        t_out.join(timeout=2)
        t_err.join(timeout=2)

        if return_code == 0 and os.path.exists(output_safetensors) and os.path.getsize(output_safetensors) > 0:
            # Clean up temporary optimizer state snapshots on successful completion
            import shutil
            try:
                prefix = f"{args.output_name}-"
                for entry in os.listdir(args.output_dir):
                    if entry.startswith(prefix) and entry.endswith("-state"):
                        state_dir = os.path.join(args.output_dir, entry)
                        if os.path.isdir(state_dir) and not os.path.islink(state_dir):
                            shutil.rmtree(state_dir, ignore_errors=True)
            except Exception as cleanup_err:
                sys.stderr.write(f"[ADAPTER] State cleanup warning: {cleanup_err}\n")

            total_elapsed = round(time.time() - start_time, 2)
            sys.stderr.write(f"[ADAPTER] Training completed successfully in {total_elapsed}s. Output: {output_safetensors}\n")
            emit_json({
                "type": "completed",
                "output_path": output_safetensors,
                "final_loss": last_loss,
                "total_steps": last_step,
                "elapsed_seconds": total_elapsed,
                "rank": args.rank,
                "alpha": args.alpha
            })
            sys.exit(0)
        else:
            err = f"sd-scripts exited with code {return_code}"
            sys.stderr.write(f"[ADAPTER ERROR] {err}\n")
            emit_json({
                "type": "failed",
                "error": err,
                "return_code": return_code
            })
            sys.exit(return_code if return_code != 0 else 1)

    finally:
        # Cleanup temp files
        for tmp_file in (dataset_toml, sample_prompts_path):
            try:
                if tmp_file and os.path.exists(tmp_file):
                    os.remove(tmp_file)
            except Exception:
                pass


if __name__ == "__main__":
    main()
