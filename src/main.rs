// main.rs
// Entry point for MetaSort_v1.0.0 – Google Photos Takeout Organizer

mod media_cleaning;
mod metadata_extraction;
mod metadata_embed;
mod sort_to_folders;
mod html_report;
mod utils;
mod csv_report;
mod filename_date_guess;
mod platform;
mod path_utils;
mod ui;

use std::io;
use std::path::PathBuf;
use std::fs;
use walkdir;
use fs_extra;
use crate::platform::{is_exiftool_available, get_installation_instructions};
use crate::ui::MetaSortUI;

/// Read one line from stdin; exit cleanly if input is closed.
fn read_line_or_exit() -> String {
    let mut input = String::new();
    match io::stdin().read_line(&mut input) {
        Ok(0) | Err(_) => std::process::exit(1),
        Ok(_) => input,
    }
}

/// Ask for the input folder until a readable one is given.
fn prompt_input_dir(message: &str) -> PathBuf {
    loop {
        println!("{}", message);
        match path_utils::validate_input_dir(&read_line_or_exit()) {
            Ok(path) => return path,
            Err(e) => {
                MetaSortUI::print_error(&e.to_string());
                println!("Please check the path and try again.\n");
            }
        }
    }
}

/// Ask for the output folder (created if missing) until a writable one is given.
fn prompt_output_dir(message: &str) -> PathBuf {
    loop {
        println!("{}", message);
        match path_utils::validate_output_dir(&read_line_or_exit()) {
            Ok(path) => return path,
            Err(e) => {
                MetaSortUI::print_error(&e.to_string());
                println!("Please choose another folder.\n");
            }
        }
    }
}

fn get_folder_size(path: &str) -> u64 {
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .map(|e| e.metadata().map(|m| m.len()).unwrap_or(0))
        .sum()
}

fn human_readable_size(size: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    match size {
        s if s >= GIB => format!("{:.2} GiB", s as f64 / GIB as f64),
        s if s >= MIB => format!("{:.2} MiB", s as f64 / MIB as f64),
        s if s >= KIB => format!("{:.2} KiB", s as f64 / KIB as f64),
        _ => format!("{} B", size),
    }
}

fn main() {
    MetaSortUI::print_header();

    // Check if exiftool is available
    if !is_exiftool_available() {
        MetaSortUI::print_error("ExifTool is not installed or not found in PATH!");
        println!("{}", get_installation_instructions());
        println!("\nPress Enter to exit...");
        let mut input = String::new();
        io::stdin().read_line(&mut input).expect("Failed to read line");
        return;
    }
    
    MetaSortUI::print_success("ExifTool found and ready!");
    let input_path = prompt_input_dir("\n📂 Please drag and drop your Google Photos Takeout folder here, or specify the folder path:");
    let input_dir = input_path.to_string_lossy().to_string();

    // Calculate input folder size and prompt for required space
    let folder_size = get_folder_size(&input_dir);
    let required_space = folder_size * 3;
    MetaSortUI::print_info(&format!("Input folder size: {}", human_readable_size(folder_size)));
    MetaSortUI::print_info(&format!("Recommended free space: {}", human_readable_size(required_space)));
    println!("Continue? (y/n)");
    let mut cont = String::new();
    io::stdin().read_line(&mut cont).expect("Failed to read line");
    if !matches!(cont.trim().to_lowercase().as_str(), "y" | "yes") {
        MetaSortUI::print_warning("Aborted by user.");
        return;
    }

    // Prompt for output folder
    let output_dir = prompt_output_dir("\n📁 Please specify the output folder where MetaSort should work (originals will be untouched):");
    let temp_dir = output_dir.join("MetaSort_temp");

    // Ask if WhatsApp/Screenshots should be separated (before processing begins)
    println!("\nDo you want to separate WhatsApp and Screenshot images? (y/n)");
    let mut wa_sc_input = String::new();
    io::stdin().read_line(&mut wa_sc_input).expect("Failed to read line");
    let separate_wa_sc = matches!(wa_sc_input.trim().to_lowercase().as_str(), "y" | "yes");
    if separate_wa_sc {
        MetaSortUI::print_success("WhatsApp and Screenshot images will be sorted into their own folders by year/month.");
    } else {
        MetaSortUI::print_info("WhatsApp and Screenshot images will be treated as regular photos.");
    }

    // Ask how to embed date/time for WhatsApp & Screenshot images
    println!("\nEmbed date/time for WhatsApp & Screenshot images based on their:\n1. Metadata\n2. Filename");
    let mut embed_input = String::new();
    io::stdin().read_line(&mut embed_input).expect("Failed to read line");
    let use_filename_date = matches!(embed_input.trim(), "2");

    // Ask how to handle media files with no matching JSON
    println!("\nIf media files have no matching .json, MetaSort should:\n1. Skip and move to 'Unknown Time'\n2. Try to guess timestamp from filename");
    let mut unpaired_input = String::new();
    io::stdin().read_line(&mut unpaired_input).expect("Failed to read line");
    let guess_dates_from_filename = matches!(unpaired_input.trim(), "2");

    // Copy input folder to MetaSort_temp in output directory
    MetaSortUI::print_section_header("Copying Files");
    MetaSortUI::print_info("Copying input folder to working directory...");
    
    let mut ui = MetaSortUI::new();
    let total_files = count_files_in_directory(&input_dir);
    ui.start_main_progress(total_files as u64, "Copying files");
    
    let mut copy_options = fs_extra::dir::CopyOptions::new();
    copy_options.copy_inside = true;
    if let Err(e) = fs_extra::dir::copy(&input_dir, &temp_dir, &copy_options) {
        MetaSortUI::print_error(&format!("Failed to copy input folder to {}: {}", temp_dir.display(), e));
        return;
    }
    
    ui.finish_progress("Copy complete!");
    MetaSortUI::print_success(&format!("All processing will happen in: {}", temp_dir.display()));

    // 1. Clean and pair media files with their JSONs (fix weird JSON names)
    MetaSortUI::print_section_header("Cleaning and Pairing Files");
    MetaSortUI::print_info("Cleaning and pairing media files with JSONs...");
    let final_output_dir = output_dir.join("MetaSort_Output");
    let cleaning_log_dir = final_output_dir.join("Technical Files").join("logs");
    media_cleaning::clean_json_filenames(temp_dir.to_str().unwrap(), &cleaning_log_dir);
    MetaSortUI::print_success("JSON filename cleaning and pairing complete!");

    // 1b. Separate WhatsApp/Screenshots if requested
    media_cleaning::separate_whatsapp_screenshots(temp_dir.to_str().unwrap(), separate_wa_sc);

    // 2. Extract metadata from JSON and embed into media files
    MetaSortUI::print_section_header("Metadata Extraction and Embedding");
    MetaSortUI::print_info("Extracting metadata from JSON and embedding into media files...");
    let (metadata, failed_guess_paths) = metadata_extraction::extract_metadata(temp_dir.to_str().unwrap(), guess_dates_from_filename);
    metadata_embed::embed_metadata_all(&metadata, &temp_dir, use_filename_date);
    MetaSortUI::print_success("Metadata extraction and embedding complete!");

    // 3. Sort files using the embedded metadata (DateTimeOriginal)
    MetaSortUI::print_section_header("Sorting Files");
    MetaSortUI::print_info("Sorting files using embedded metadata...");
    sort_to_folders::sort_files_to_folders(&temp_dir, &final_output_dir, &failed_guess_paths, separate_wa_sc);
    MetaSortUI::print_success("All done! Check your output and logs for details.");

    // 4. Move technical folders into Technical Files
    let technical_dir = final_output_dir.join("Technical Files");
    let _ = fs::create_dir_all(&technical_dir);
    for folder in &["CSV Report", "Json Files", "logs"] {
        let src = final_output_dir.join(folder);
        let dst = technical_dir.join(folder);
        if src.exists() {
            let _ = fs_extra::dir::move_dir(&src, &dst, &fs_extra::dir::CopyOptions::new());
        }
    }

    // 5. HTML summary report
    let photos = count_files(&final_output_dir.join("Media Files/Photos"));
    let videos = count_files(&final_output_dir.join("Media Files/Videos"));
    let whatsapp = count_files(&final_output_dir.join("Media Files/Whatsapp"));
    let screenshots = count_files(&final_output_dir.join("Media Files/Screenshots"));
    let unknown = count_files(&final_output_dir.join("Media Files/Unknown Time"));
    let mkv = count_files(&final_output_dir.join("Media Files/mkv_files"));
    let total = photos + videos + whatsapp + screenshots + unknown + mkv;
    let errors = count_log_errors(&final_output_dir.join("Technical Files/logs"));
    let csv_files = vec!["photos.csv", "videos.csv", "unknown_time.csv", "mkv_files.csv"];
    let log_files = vec!["rename_log.txt", "media_cleaning.log", "metadata_extraction.log", "metadata_embedding.log", "sorting.log"];
    let metadata_fields: Vec<&str> = if let Some(meta) = metadata.first() {
        let mut fields = vec!["media_path", "json_path"];
        if meta.exif_date.is_some() { fields.push("exif_date"); }
        if meta.gps_latitude.is_some() { fields.push("gps_latitude"); }
        if meta.gps_longitude.is_some() { fields.push("gps_longitude"); }
        if meta.gps_altitude.is_some() { fields.push("gps_altitude"); }
        if meta.camera_make.is_some() { fields.push("camera_make"); }
        if meta.camera_model.is_some() { fields.push("camera_model"); }
        fields
    } else {
        vec!["media_path", "json_path", "exif_date", "gps_latitude", "gps_longitude", "gps_altitude", "camera_make", "camera_model"]
    };
    html_report::generate_html_report(
        &final_output_dir,
        total, photos, videos, whatsapp, screenshots, unknown, mkv, errors,
        &csv_files, &log_files, &metadata_fields,
    );

    // Print summary
    MetaSortUI::print_summary(
        photos, videos, whatsapp, screenshots, unknown, mkv, errors,
        &final_output_dir.to_string_lossy()
    );

    // Delete MetaSort_temp folder after all processing
    if temp_dir.exists() {
        match fs_extra::dir::remove(&temp_dir) {
            Ok(_) => MetaSortUI::print_info(&format!("Deleted temporary folder: {}", temp_dir.display())),
            Err(e) => MetaSortUI::print_warning(&format!("Could not delete temporary folder: {} (Error: {})", temp_dir.display(), e)),
        }
    }
    
    MetaSortUI::print_footer();
}

fn count_files(dir: &PathBuf) -> usize {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .count()
}

fn count_files_in_directory(path: &str) -> usize {
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .count()
}

fn count_log_errors(logs_dir: &PathBuf) -> usize {
    let mut errors = 0;
    if let Ok(entries) = fs::read_dir(logs_dir) {
        for entry in entries.flatten() {
            if let Ok(content) = fs::read_to_string(entry.path()) {
                errors += content.matches("❌").count();
            }
        }
    }
    errors
} 