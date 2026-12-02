use csv::ReaderBuilder;
use either::Either;
use glob::glob;
use serde::{self, Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use std::{
    collections::HashMap,
    error::Error,
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Stdin},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use zoe::iter_utils::ProcessResultsExt;

/////////////// Structs to hold IRMA data ///////////////
///
///QC structs
#[derive(Debug, Deserialize)]
pub struct QCSettings {
    pub med_cov: u32,
    pub minor_vars: u32,
    pub stop_codon_restricted_proteins: String,
    pub perc_ref_covered: u32,
    pub negative_control_perc: u32,
    pub negative_control_perc_exception: u32,
    pub positive_control_minimum: u32,
    pub padded_consensus: bool,
    #[serde(default)]
    pub med_spike_cov: Option<u32>,
    #[serde(default)]
    pub perc_ref_spike_covered: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct QCConfig {
    #[serde(rename = "ont-flu")]
    pub ont_flu: QCSettings,
    #[serde(rename = "ont-sc2-spike")]
    pub ont_sc2_spike: QCSettings,
    #[serde(rename = "illumina-flu")]
    pub illumina_flu: QCSettings,
    #[serde(rename = "illumina-sc2")]
    pub illumina_sc2: QCSettings,
    #[serde(rename = "ont-sc2")]
    pub ont_sc2: QCSettings,
    #[serde(rename = "illumina-rsv")]
    pub illumina_rsv: QCSettings,
    #[serde(rename = "ont-rsv")]
    pub ont_rsv: QCSettings,
}

//This function is needed to read in the NA in positions as 0 below
fn string_to_int<'de, D>(deserializer: D) -> Result<i32, D::Error>
where
    D: Deserializer<'de>,
{
    let s: String = Deserialize::deserialize(deserializer)?;
    if s == "NA" {
        Ok(0)
    } else {
        s.parse::<i32>().map_err(serde::de::Error::custom)
    }
}

/// Deserialize IRMA frequency values, treating `NA` markers as null
pub fn deserialize_optional_frequency<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<String>::deserialize(deserializer)?;
    match value.as_deref().map(str::trim) {
        None | Some("" | "NA") => Ok(None),
        Some(value) => value
            .parse::<f64>()
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

/// Deserialize optional integers, treating `NA`, `-` and empty values as null
pub fn deserialize_optional_int<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<String>::deserialize(deserializer)?;
    match value.as_deref().map(str::trim) {
        None | Some("" | "NA" | "-") => Ok(None),
        Some(v) => v
            .parse::<i32>()
            .or_else(|_| v.parse::<f64>().map(|f| f as i32))
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

/// Deserialize optional f32 values, treating `NA` and empty values as null
pub fn deserialize_optional_f32<'de, D>(deserializer: D) -> Result<Option<f32>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<String>::deserialize(deserializer)?;
    match value.as_deref().map(str::trim) {
        None | Some("" | "NA" | "-") => Ok(None),
        Some(v) => v.parse::<f32>().map(Some).map_err(serde::de::Error::custom),
    }
}

/// Coverage struct
#[derive(Clone, Debug, Deserialize)]
struct CoverageDataNoId {
    #[serde(rename = "Reference_Name")]
    pub reference_name: String,
    #[serde(rename = "Position")]
    #[serde(deserialize_with = "string_to_int")]
    pub position: i32,
    #[serde(rename = "Coverage Depth")]
    pub coverage_depth: i32,
    #[serde(rename = "Consensus")]
    pub consensus: String,
    #[serde(rename = "Deletions")]
    pub deletions: i32,
    #[serde(rename = "Ambiguous")]
    pub ambiguous: i32,
    #[serde(rename = "Consensus_Count")]
    pub consensus_count: i32,
    #[serde(rename = "Consensus_Average_Quality")]
    pub consensus_avg_quality: f64,
    #[serde(rename = "HMM_Position")]
    #[serde(default, deserialize_with = "deserialize_optional_int")]
    pub hmm_position: Option<i32>,
    #[serde(rename = "Run_ID")]
    pub run_id: Option<String>,
    #[serde(rename = "Instrument")]
    pub instrument: Option<String>,
}

/// Coverage struct
#[derive(Serialize, Debug, Clone)]
pub struct CoverageData {
    #[serde(rename = "Sample")]
    pub sample_id: String,
    #[serde(rename = "Reference_Name")]
    pub reference_name: String,
    #[serde(rename = "Position")]
    #[serde(deserialize_with = "string_to_int")]
    pub position: i32,
    #[serde(rename = "Coverage Depth")]
    pub coverage_depth: i32,
    #[serde(rename = "Consensus")]
    pub consensus: String,
    #[serde(rename = "Deletions")]
    pub deletions: i32,
    #[serde(rename = "Ambiguous")]
    pub ambiguous: i32,
    #[serde(rename = "Consensus_Count")]
    pub consensus_count: i32,
    #[serde(rename = "Consensus_Average_Quality")]
    pub consensus_avg_quality: f64,
    #[serde(rename = "HMM_Position")]
    pub hmm_position: Option<i32>,
    #[serde(rename = "Run_ID")]
    pub run_id: Option<String>,
    #[serde(rename = "Instrument")]
    pub instrument: Option<String>,
}

impl DeserializeWithSampleId for CoverageData {
    type NoId = CoverageDataNoId;

    fn set_sample_id(no_id: Self::NoId, sample_id: &str) -> Self {
        Self {
            sample_id: sample_id.to_string(),
            reference_name: no_id.reference_name,
            position: no_id.position,
            coverage_depth: no_id.coverage_depth,
            consensus: no_id.consensus,
            deletions: no_id.deletions,
            ambiguous: no_id.ambiguous,
            consensus_count: no_id.consensus_count,
            consensus_avg_quality: no_id.consensus_avg_quality,
            hmm_position: no_id.hmm_position,
            run_id: no_id.run_id,
            instrument: no_id.instrument,
        }
    }
}

/// Reads struct
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ReadsData {
    #[serde(rename = "Sample")]
    pub sample_id: Option<String>,
    #[serde(rename = "Record")]
    pub record: String,
    #[serde(rename = "Reads")]
    pub reads: u32,
    #[serde(rename = "Patterns")]
    pub patterns: Option<String>,
    #[serde(rename = "PairsAndWidows")]
    pub pairs_and_windows: Option<String>,
    #[serde(rename = "Stage")]
    pub stage: Option<String>,
    #[serde(rename = "Run_ID")]
    pub run_id: Option<String>,
    #[serde(rename = "Instrument")]
    pub instrument: Option<String>,
    #[serde(rename = "Percent Mapping")]
    #[serde(default, deserialize_with = "deserialize_optional_f32")]
    pub percent_mapping: Option<f32>,
}

/// Minor Variant struct
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MinorVariantsData {
    #[serde(rename = "Sample")]
    pub sample_id: Option<String>,
    #[serde(rename = "Reference_Name")]
    pub reference: String,
    #[serde(rename = "HMM_Position")]
    #[serde(default, deserialize_with = "deserialize_optional_int")]
    pub reference_position: Option<i32>,
    #[serde(rename = "Position")]
    pub sample_position: i32,
    #[serde(rename = "Total")]
    pub coverage: i32,
    #[serde(rename = "Consensus_Allele")]
    pub consensus_allele: String,
    #[serde(rename = "Minority_Allele")]
    pub minority_allele: String,
    #[serde(rename = "Consensus_Count")]
    pub consensus_count: i32,
    #[serde(rename = "Minority_Count")]
    pub minority_count: i32,
    #[serde(rename = "Minority_Frequency")]
    #[serde(default, deserialize_with = "deserialize_optional_frequency")]
    pub minority_frequency: Option<f64>,
    #[serde(rename = "Run_ID")]
    pub run_id: Option<String>,
    #[serde(rename = "Instrument")]
    pub instrument: Option<String>,
}

/// Struct to hold filtered and unfiltered minor variants data
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MinorVariantDataCollection {
    pub filtered_minor_variants: Vec<MinorVariantsData>,
    pub all_minor_variants: Vec<MinorVariantsData>,
}

/// Indel struct
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct IndelsData {
    #[serde(rename = "Sample")]
    pub sample_id: Option<String>,
    #[serde(rename = "Reference_Name")]
    pub reference_name: String,
    #[serde(rename = "HMM_Position")]
    pub reference_upstream_position: Option<String>,
    #[serde(rename = "Upstream_Position")]
    pub sample_upstream_position: Option<String>,
    #[serde(rename = "Insert")]
    pub insert: Option<String>,
    #[serde(rename = "Length")]
    #[serde(default, deserialize_with = "deserialize_optional_int")]
    pub length: Option<i32>,
    #[serde(rename = "Context")]
    pub context: String,
    #[serde(rename = "Called")]
    pub called: String,
    #[serde(rename = "Count")]
    pub count: i32,
    #[serde(rename = "Total")]
    pub total: i32,
    #[serde(rename = "Frequency")]
    #[serde(default, deserialize_with = "deserialize_optional_frequency")]
    pub frequency: Option<f64>,
    #[serde(rename = "Average_Quality")]
    pub average_quality: Option<String>,
    #[serde(rename = "ConfidenceNotMacErr")]
    pub confidence_not_mac_err: Option<String>,
    #[serde(rename = "PairedUB")]
    pub paired_ub: String,
    #[serde(rename = "QualityUB")]
    pub quality_ub: Option<String>,
    #[serde(rename = "Run_ID")]
    pub run_id: Option<String>,
    #[serde(rename = "Instrument")]
    pub instrument: Option<String>,
}

/// Alleles struct
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct AllAllelesData {
    #[serde(rename = "Sample")]
    pub sample_id: Option<String>,
    #[serde(rename = "Reference_Name")]
    pub reference: String,
    #[serde(rename = "Position")]
    pub position: i32,
    #[serde(rename = "Allele")]
    pub allele: String,
    #[serde(rename = "Count")]
    pub allele_count: i32,
    #[serde(rename = "Total")]
    pub total_count: i32,
    #[serde(rename = "Frequency")]
    #[serde(default, deserialize_with = "deserialize_optional_frequency")]
    pub allele_frequency: Option<f64>,
    #[serde(rename = "Average_Quality")]
    pub average_quality: String,
    #[serde(rename = "ConfidenceNotMacErr")]
    pub confidence_not_machine_error: String,
    #[serde(rename = "PairedUB")]
    #[serde(default, deserialize_with = "deserialize_optional_frequency")]
    pub paired_ub: Option<f64>,
    #[serde(rename = "QualityUB")]
    #[serde(default, deserialize_with = "deserialize_optional_frequency")]
    pub quality_ub: Option<f64>,
    #[serde(rename = "Allele_Type")]
    pub allele_type: String,
    #[serde(rename = "HMM_Position")]
    #[serde(default, deserialize_with = "deserialize_optional_int")]
    pub reference_upstream_position: Option<i32>,
    #[serde(rename = "Run_ID")]
    pub run_id: Option<String>,
    #[serde(rename = "Instrument")]
    pub instrument: Option<String>,
}

/// Run Info struct
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RunInfo {
    #[serde(rename = "program_name")]
    pub program_name: Option<String>,
    #[serde(rename = "PROGRAM")]
    pub program: Option<String>,
    #[serde(rename = "Iterative Refinement Meta-Assembler (IRMA)")]
    pub irma: Option<String>,
    #[serde(rename = "Run_ID")]
    pub run_id: Option<String>,
    #[serde(rename = "Instrument")]
    pub instrument: Option<String>,
    #[serde(rename = "Timestamp")]
    pub timestamp: Option<String>,
}

#[derive(Debug)]
pub struct SeqData {
    pub name: String,
    pub sequence: String,
}

/////////////// Structs to hold dais-ribosome data ///////////////

/// Dais Sequence Data
#[derive(Deserialize, Debug)]
pub struct DaisSeqData {
    #[serde(rename = "ID")]
    pub sample_id: String,
    #[serde(rename = "C_type")]
    pub ctype: String,
    #[serde(rename = "Ref_ID")]
    pub reference: String,
    #[serde(rename = "Protein")]
    pub protein: String,
    #[serde(rename = "VH")]
    pub vh: Option<String>,
    #[serde(rename = "AA_seq")]
    pub aa_seq: String,
    #[serde(rename = "AA_aln")]
    pub aa_aln: String,
    #[serde(rename = "CDS_ID")]
    pub cds_id: Option<String>,
    #[serde(rename = "Insertion")]
    pub insertion: String,
    #[serde(rename = "Shift_Insert")]
    pub insertions_shift_frame: String,
    #[serde(rename = "CDS_seq")]
    pub cds_sequence: String,
    #[serde(rename = "CDS_aln")]
    pub aligned_cds_sequence: String,
    #[serde(rename = "Query_nt_coordinates")]
    pub reference_nt_positions: String,
    #[serde(rename = "CDS_nt_coordinates")]
    pub sample_nt_positions: String,
    #[serde(default)]
    pub aa_reference_id: Option<String>,
}

/// `DIstat` Data
#[derive(Serialize, Deserialize, Debug)]
pub struct DIStatData {
    pub run_id: String,
    pub sample_id: String,
    pub segment: String,
    pub prime5: String,
    pub prime3: String,
    pub di_ratios_5prime_3prime: String,
}

/////////////// Structs to hold nextcalde data ///////////////

/// Nextclade Data
#[derive(Serialize, Deserialize, Debug)]
pub struct NextcladeData {
    pub dataset: Option<String>,
    #[serde(rename = "index")]
    pub index: Option<String>,
    #[serde(rename = "seqName")]
    pub seq_name: String,
    #[serde(rename = "clade")]
    pub clade: Option<String>,
    #[serde(rename = "short-clade")]
    pub short_clade: Option<String>,
    #[serde(rename = "subclade")]
    pub subclade: Option<String>,
    #[serde(rename = "clade_who")]
    pub clade_who: Option<String>,
    #[serde(rename = "Nextclade_pango")]
    pub nextclade_pango: Option<String>,
    pub sample_id: Option<String>,
}

trait DeserializeWithSampleId: Sized {
    type NoId: for<'de> Deserialize<'de>;

    fn set_sample_id(no_id: Self::NoId, sample_id: &str) -> Self;

    /// Read tab-delimited data and include the sample name
    fn parse<R: Read>(
        reader: R,
        has_headers: bool,
        sample_id: &str,
    ) -> Result<Vec<Self>, csv::Error> {
        let mut rdr = ReaderBuilder::new()
            .has_headers(has_headers)
            .delimiter(b'\t')
            .from_reader(reader);

        rdr.deserialize().process_results(|records| {
            records
                .map(|record| Self::set_sample_id(record, sample_id))
                .collect::<Vec<_>>()
        })
    }
}

/////////////// Imp for the process_txt_with_sample_function ///////////////

/// Define a trait for structs that have a `sample_id` field
trait GetSampleId {
    fn set_sample_id(&mut self, sample_id: String);
}

// Implement the trait for CoverageData
impl GetSampleId for CoverageData {
    fn set_sample_id(&mut self, sample_id: String) {
        self.sample_id = sample_id;
    }
}

// Implement the trait for ReadsData
impl GetSampleId for ReadsData {
    fn set_sample_id(&mut self, sample_id: String) {
        self.sample_id = Some(sample_id);
    }
}

// Implement the trait for AllelesData
impl GetSampleId for MinorVariantsData {
    fn set_sample_id(&mut self, sample_id: String) {
        self.sample_id = Some(sample_id);
    }
}

// Implement the trait for IndelsData
impl GetSampleId for IndelsData {
    fn set_sample_id(&mut self, sample_id: String) {
        self.sample_id = Some(sample_id);
    }
}

// Implement the trait for IndelsData
impl GetSampleId for AllAllelesData {
    fn set_sample_id(&mut self, sample_id: String) {
        self.sample_id = Some(sample_id);
    }
}

/////////////// Data reading functions for IRMA///////////////

/// Creating a reader for processing files
pub fn create_reader(path: &PathBuf) -> io::Result<BufReader<Either<File, Stdin>>> {
    if path.to_str() == Some("-") {
        // If the path is "-", use stdin
        Ok(BufReader::new(Either::Right(io::stdin())))
    } else {
        // Otherwise, open the file at the given path
        let file = OpenOptions::new().read(true).open(path).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("Could not open file '{}': {}", path.display(), e),
            )
        })?;
        Ok(BufReader::new(Either::Left(file)))
    }
}

/// Reads in csv file - currently only used for samplesheet
pub fn read_csv<T: DeserializeOwned, R: std::io::Read>(
    reader: R,
    has_headers: bool,
) -> Result<Vec<T>, Box<dyn std::error::Error>> {
    let mut rdr = ReaderBuilder::new()
        .has_headers(has_headers)
        .delimiter(b',')
        .from_reader(reader);

    let mut records = Vec::new();
    for result in rdr.deserialize() {
        let record: T = result?;
        records.push(record);
    }

    Ok(records)
}

/// Reads in yaml file - currently only used for qc yaml
pub fn read_yaml<R: std::io::Read>(reader: R) -> Result<QCConfig, Box<dyn std::error::Error>> {
    let mut contents = String::new();
    let mut buf_reader = BufReader::new(reader);
    buf_reader.read_to_string(&mut contents)?;
    let config: QCConfig = serde_yaml_ng::from_str(&contents)?;
    Ok(config)
}

/// Extract the sample name from the file path
fn extract_sample_name(path: &Path) -> Result<String, Box<dyn Error>> {
    let mut current = path;

    // Go up three levels to get sample name
    for _ in 0..3 {
        current = current
            .parent()
            .ok_or("Failed to extract sample name from path.")?;
    }

    Ok(current
        .file_name()
        .ok_or("No directory name found.")?
        .to_string_lossy()
        .into_owned())
}

/// Read tab-delimited data and include the sample name
///
/// This builds a csv reader and tacks on the provided `sample_id` to the
/// deserialized struct created for each row in the csv
fn process_txt_with_sample<R, T>(
    reader: R,
    has_headers: bool,
    sample_id: &str,
) -> Result<Vec<T>, Box<dyn std::error::Error>>
where
    R: Read,
    T: for<'de> Deserialize<'de> + GetSampleId,
{
    let mut rdr = ReaderBuilder::new()
        .has_headers(has_headers)
        .delimiter(b'\t')
        .from_reader(reader);

    let mut records: Vec<T> = Vec::new();
    for result in rdr.deserialize() {
        let mut record: T = result?;
        record.set_sample_id(sample_id.to_string());
        records.push(record);
    }

    Ok(records)
}

/// Read tab-delimited data and include the sample name
fn process_txt_without_sample<R, T>(reader: R, has_headers: bool) -> Vec<T>
where
    R: Read,
    T: for<'de> Deserialize<'de>,
{
    let mut rdr = ReaderBuilder::new()
        .has_headers(has_headers)
        .delimiter(b'\t')
        .from_reader(reader);

    let mut records: Vec<T> = Vec::new();
    for result in rdr.deserialize() {
        match result {
            Ok(record) => {
                // Successfully deserialized record
                records.push(record);
            }
            Err(e) => {
                // Log a warning and skip the invalid record
                eprintln!("Warning: Failed to deserialize record: {e}");
            }
        }
    }

    records
}
/// Convert string of proteins to Vec<String> for stop codon
#[allow(clippy::must_use_candidate)]
pub fn split_by_comma(input: &str) -> Vec<String> {
    input
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_string())
        .collect()
}

/// Read in the coverage files made by IRMA and save to a vector of `CoverageData`
pub fn coverage_data_collection(
    irma_path: impl AsRef<Path>,
    platform: &str,
    runid: &str,
    virus: &str,
) -> Result<Vec<CoverageData>, Box<dyn std::error::Error>> {
    let pattern = if virus.to_lowercase() == "sc2-spike" {
        format!("{}/**/*coverage.a2m.txt", irma_path.as_ref().display())
    } else {
        format!("{}/**/*coverage.txt", irma_path.as_ref().display())
    };

    let mut cov_data: Vec<CoverageData> = Vec::new();

    // Iterate over all files matching the pattern and get the sample name from file
    for entry in glob(&pattern).expect("Failed to read glob pattern") {
        match entry {
            Ok(path) => {
                let sample = extract_sample_name(&path)?;
                let file = File::open(&path)?;
                let reader = BufReader::new(file);

                // Read the data from the file and include the sample name
                let mut records = CoverageData::parse(reader, true, &sample)?;

                // If virus is "sc2-spike", replace position with hmm_position
                if virus == "sc2-spike" {
                    for line in &mut records {
                        line.position = line.hmm_position.unwrap_or(0);
                    }
                }

                for line in &mut records {
                    line.run_id = Some(runid.to_string());
                    line.instrument = Some(platform.to_string());
                }
                cov_data.append(&mut records);
            }
            Err(e) => println!("Error reading file: {e}"),
        }
    }

    Ok(cov_data)
}

/// Collect read data created by IRMA and save to vector of `ReadsData`
pub fn reads_data_collection(
    irma_path: impl AsRef<Path>,
    platform: &str,
    runid: &str,
) -> Result<Vec<ReadsData>, Box<dyn std::error::Error>> {
    let pattern = format!("{}/**/READ_COUNTS.txt", irma_path.as_ref().display());

    let mut reads_data: Vec<ReadsData> = Vec::new();

    // Iterate over all files matching the pattern and get the sample name from file
    for entry in glob(&pattern).expect("Failed to read glob pattern") {
        match entry {
            Ok(path) => {
                let sample = extract_sample_name(&path)?;
                let file = File::open(&path)?;
                let reader = BufReader::new(file);

                // Read the data from the file and include the sample name
                let mut records: Vec<ReadsData> = process_txt_with_sample(reader, true, &sample)?;
                for line in &mut records {
                    line.run_id = Some(runid.to_string());
                    line.instrument = Some(platform.to_string());
                    if let Some(first_char) = line.record.chars().next() {
                        line.stage = Some(first_char.to_string());
                    }
                }

                reads_data.append(&mut records);
            }
            Err(e) => println!("Error reading file: {e}"),
        }
    }
    Ok(reads_data)
}

/// Collecting minor vairant data created by IRMA and save to two vectors of `MinorVariantsData`
/// One vector contains filtered minor variants (frequency >= 0.05), and the other contains all minor variants.
pub fn minor_variant_data_collection(
    irma_path: &Path,
    platform: &str,
    runid: &str,
) -> Result<MinorVariantDataCollection, Box<dyn std::error::Error>> {
    let pattern = format!("{}/**/*variants.txt", irma_path.to_string_lossy());

    let mut filtered_minor_variants: Vec<MinorVariantsData> = Vec::new();
    let mut all_minor_variants: Vec<MinorVariantsData> = Vec::new();

    // Iterate over all files matching the pattern and get the sample name from file
    for entry in glob(&pattern).expect("Failed to read glob pattern") {
        match entry {
            Ok(path) => {
                let sample = extract_sample_name(&path)?;
                let file = File::open(&path)?;
                let reader = BufReader::new(file);

                // Read the data from the file and include the sample name
                let mut records: Vec<MinorVariantsData> =
                    process_txt_with_sample(reader, true, &sample)?;

                // Add platform and runid to each record
                for record in &mut records {
                    record.instrument = Some(platform.to_string());
                    record.run_id = Some(runid.to_string());

                    // Round minority_frequency to 3 decimal places when IRMA supplied it.
                    record.minority_frequency = record
                        .minority_frequency
                        .map(|frequency| (frequency * 1000.0).round() / 1000.0);
                }

                // Separate records into filtered and unfiltered vectors
                for record in records {
                    if record
                        .minority_frequency
                        .is_some_and(|frequency| frequency >= 0.05)
                    {
                        filtered_minor_variants.push(record.clone());
                    }
                    all_minor_variants.push(record);
                }
            }
            Err(e) => println!("Error reading file: {e}"),
        }
    }

    Ok(MinorVariantDataCollection {
        filtered_minor_variants,
        all_minor_variants,
    })
}

/// Collect indel data and save to vector of `IndelsData`
///
/// Note that insertions and deletions are being added to the same
/// `Vec<Indelsdata>`
pub fn indels_data_collection(
    irma_path: impl AsRef<Path>,
    platform: &str,
    runid: &str,
) -> Result<Vec<IndelsData>, Box<dyn std::error::Error>> {
    let pattern1 = format!("{}/**/*insertions.txt", irma_path.as_ref().display());
    let pattern2 = format!("{}/**/*deletions.txt", irma_path.as_ref().display());

    let mut indels_data: Vec<IndelsData> = Vec::new();

    // Iterate over all files matching the pattern1 (Insertions) and get the sample name from file
    for entry in glob(&pattern1).expect("Failed to read glob pattern") {
        match entry {
            Ok(path) => {
                let sample = extract_sample_name(&path)?;
                let file = File::open(&path)?;
                let reader = BufReader::new(file);

                // Read the data from the file and include the sample name
                let mut records: Vec<IndelsData> = process_txt_with_sample(reader, true, &sample)?;
                // Add platform and runid to each record
                for record in &mut records {
                    record.instrument = Some(platform.to_string());
                    record.run_id = Some(runid.to_string());
                }
                indels_data.append(&mut records);
            }
            Err(e) => println!("Error reading file: {e}"),
        }
    }

    // Iterate over all files matching the pattern2 (Deletions) and get the sample name from file
    for entry in glob(&pattern2).expect("Failed to read glob pattern") {
        match entry {
            Ok(path) => {
                let sample = extract_sample_name(&path)?;
                let file = File::open(&path)?;
                let reader = BufReader::new(file);

                // Read the data from the file and include the sample name
                let mut records: Vec<IndelsData> = process_txt_with_sample(reader, true, &sample)?;
                // Add platform and runid to each record
                for record in &mut records {
                    record.instrument = Some(platform.to_string());
                    record.run_id = Some(runid.to_string());
                }
                indels_data.append(&mut records);
            }
            Err(e) => println!("Error reading file: {e}"),
        }
    }
    Ok(indels_data)
}

/// Collecting allele data created by IRMA and save to a vector of `AllAllelesData`
pub fn all_alleles_data_collection(
    irma_path: &Path,
    platform: &str,
    runid: &str,
) -> Result<Vec<AllAllelesData>, Box<dyn std::error::Error>> {
    let pattern = format!("{}/**/*allAlleles.txt", irma_path.to_string_lossy());

    let mut all_alleles: Vec<AllAllelesData> = Vec::new();

    // Iterate over all files matching the pattern and get the sample name from file
    for entry in glob(&pattern).expect("Failed to read glob pattern") {
        match entry {
            Ok(path) => {
                let sample = extract_sample_name(&path)?;
                let file = File::open(&path)?;
                let reader = BufReader::new(file);

                // Read the data from the file and include the sample name
                let mut records: Vec<AllAllelesData> =
                    process_txt_with_sample(reader, true, &sample)?;

                // Add platform and runid to each record
                for record in &mut records {
                    record.instrument = Some(platform.to_string());
                    record.run_id = Some(runid.to_string());
                }

                // Add the records to all_alleles
                all_alleles.extend(records);
            }
            Err(e) => println!("Error reading file: {e}"),
        }
    }

    Ok(all_alleles)
}

/// Read in IRMA amended consensus fasta files to `SeqData` struct
pub fn amended_consensus_data_collection(
    irma_path: impl AsRef<Path>,
    organism: &str,
) -> Result<Vec<SeqData>, Box<dyn std::error::Error>> {
    // Determine the glob pattern based on the organism
    let pattern = if organism == "flu" || organism == "sc2-spike" {
        format!("{}/**/*fa", irma_path.as_ref().display())
    } else {
        format!("{}/**/*pad.fa", irma_path.as_ref().display())
    };

    let mut seq_data: Vec<SeqData> = Vec::new();

    // Iterate over all files matching the pattern
    for entry in glob(&pattern).expect("Failed to read glob pattern") {
        match entry {
            Ok(path) => {
                let file = File::open(&path)?;
                let reader = BufReader::new(file);

                // Parse the file line by line (assuming FASTA format)
                let mut current_name = String::new();
                let mut current_sequence = String::new();

                for line in reader.lines() {
                    let line = line?;
                    if let Some(line) = line.strip_prefix('>') {
                        // If there's an existing sequence, save it
                        if !current_name.is_empty() {
                            seq_data.push(SeqData {
                                name: current_name.clone(),
                                sequence: current_sequence.clone(),
                            });
                        }
                        // Start a new sequence
                        current_name = line.to_string();
                        current_sequence.clear();
                    } else {
                        // Append to the current sequence
                        current_sequence.push_str(&line);
                    }
                }

                // Save the last sequence
                if !current_name.is_empty() {
                    seq_data.push(SeqData {
                        name: current_name,
                        sequence: current_sequence,
                    });
                }
            }
            Err(e) => println!("Error reading file: {e}"),
        }
    }

    Ok(seq_data)
}

/// Function to collect reference lengths from IRMA outputs
pub fn get_reference_lens(
    irma_path: impl AsRef<Path>,
) -> Result<HashMap<String, usize>, Box<dyn std::error::Error>> {
    let pattern = format!("{}/**/R0*ref", irma_path.as_ref().display());

    let mut ref_len_map: HashMap<String, usize> = HashMap::new();

    for entry in glob(&pattern)? {
        match entry {
            Ok(path) => {
                let file = File::open(&path)?;
                let reader = BufReader::new(file);

                let mut ref_name = String::new();
                let mut current_sequence = String::new();

                for line in reader.lines() {
                    let line = line?;
                    if let Some(line) = line.strip_prefix('>') {
                        if !ref_name.is_empty() {
                            // Remove "{S1}" suffix if present - sc2 situations
                            if ref_name.ends_with("{S1}") {
                                ref_name.truncate(ref_name.len() - 4);
                            }
                            ref_len_map.insert(ref_name.clone(), current_sequence.len());
                        }
                        ref_name = line.to_string();
                        current_sequence.clear();
                    } else {
                        current_sequence.push_str(&line);
                    }
                }

                if !ref_name.is_empty() {
                    // Remove "{S1}" suffix if present - sc2 situations
                    if ref_name.ends_with("{S1}") {
                        ref_name.truncate(ref_name.len() - 4);
                    }
                    ref_len_map.insert(ref_name, current_sequence.len());
                }
            }
            Err(e) => println!("Error reading file: {e}"),
        }
    }

    Ok(ref_len_map)
}

/// Function to get the current timestamp in the desired format
///
/// For `irma_config` file - ingest of `run_info.txt`
fn get_current_timestamp() -> String {
    let now = SystemTime::now();
    match now.duration_since(UNIX_EPOCH) {
        Ok(duration) => {
            let secs = duration.as_secs();
            let nanos = duration.subsec_nanos();
            format_timestamp(secs, nanos)
        }
        Err(_) => "1970-01-01 00:00:00.000000".to_string(), // Fallback in case of error
    }
}

/// Function to get timestamp into correct format for CDP.
///
/// Accounts for leap years. For `irma_config` file - ingest of `run_info.txt`
fn format_timestamp(secs: u64, nanos: u32) -> String {
    const SECONDS_IN_MINUTE: u64 = 60;
    const SECONDS_IN_HOUR: u64 = 3600;
    const SECONDS_IN_DAY: u64 = 86400;

    // Days in each month (non-leap year)
    const DAYS_IN_MONTH: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

    // Calculate days since UNIX epoch
    let mut days_since_epoch = secs / SECONDS_IN_DAY;

    // Calculate year
    let mut year = 1970;
    while days_since_epoch >= days_in_year(year) {
        days_since_epoch -= days_in_year(year);
        year += 1;
    }

    // Determine if current year is a leap year
    let is_leap_year = is_leap_year(year);

    // Calculate month and day
    let mut month = 0;
    let mut day = days_since_epoch + 1; // Days are 1-based
    for (i, &days_in_month) in DAYS_IN_MONTH.iter().enumerate() {
        let days_in_this_month = if i == 1 && is_leap_year {
            29
        } else {
            days_in_month
        };
        if day > u64::from(days_in_this_month) {
            day -= u64::from(days_in_this_month);
        } else {
            month = i + 1; // Months are 1-based
            break;
        }
    }

    // Calculate hours, minutes, seconds
    let remaining_secs = secs % SECONDS_IN_DAY;
    let hours = remaining_secs / SECONDS_IN_HOUR;
    let minutes = (remaining_secs % SECONDS_IN_HOUR) / SECONDS_IN_MINUTE;
    let seconds = remaining_secs % SECONDS_IN_MINUTE;

    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:06}",
        year,
        month,
        day,
        hours,
        minutes,
        seconds,
        nanos / 1000
    )
}

/// Helper function to determine if a year is a leap year
fn is_leap_year(year: u64) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

/// Helper function to calculate the number of days in a year
fn days_in_year(year: u64) -> u64 {
    if is_leap_year(year) { 366 } else { 365 }
}

/// Collect read info created by IRMA and save to struct of `RunInfo`
pub fn run_info_collection(
    irma_path: impl AsRef<Path>,
    platform: &str,
    runid: &str,
) -> Result<Vec<RunInfo>, Box<dyn std::error::Error>> {
    let pattern = format!("{}/**/run_info.txt", irma_path.as_ref().display());

    let mut run_info: Vec<RunInfo> = Vec::new();

    // Start to iterate over all files matching the pattern
    for entry in glob(&pattern).expect("Failed to read glob pattern") {
        match entry {
            Ok(path) => {
                let file = File::open(&path)?;
                let reader = BufReader::new(file);

                // Read the data from the file
                let mut records: Vec<RunInfo> = process_txt_without_sample(reader, true);
                for line in &mut records {
                    line.run_id = Some(runid.to_string());
                    line.instrument = Some(platform.to_string());
                    line.timestamp = Some(get_current_timestamp());
                }
                run_info.extend(records);

                // Break after processing the first valid file
                break;
            }
            Err(e) => println!("Error reading file: {e}"),
        }
    }

    Ok(run_info)
}

/////////////// Data reading functions for DAIS-ribosome ///////////////

/// Read tab-delimited data a without including sample name
pub fn process_txt<R, T>(reader: R, has_headers: bool) -> Result<Vec<T>, Box<dyn std::error::Error>>
where
    R: Read,
    T: for<'de> Deserialize<'de>,
{
    let mut rdr = ReaderBuilder::new()
        .has_headers(has_headers)
        .delimiter(b'\t')
        .from_reader(reader);

    let mut records: Vec<T> = Vec::new();
    for result in rdr.deserialize() {
        let record: T = result?;
        records.push(record);
    }

    Ok(records)
}

/// Read in dais-ribosome ins file fto `DaisSeqData` struct
pub fn dais_sequence_data_collection(
    dais_path: impl AsRef<Path>,
) -> Result<Vec<DaisSeqData>, Box<dyn std::error::Error>> {
    // Construct the glob pattern for matching files
    //If using * situation, you will have to use glob
    let pattern = format!("{}DAIS_ribosome.seq", dais_path.as_ref().display());

    let mut dais_seq_data: Vec<DaisSeqData> = Vec::new();

    // Use the glob crate to find all matching files
    for entry in glob(&pattern)? {
        match entry {
            Ok(path) => {
                let file = File::open(&path)?;
                let reader = BufReader::new(file);
                let mut records: Vec<DaisSeqData> = process_txt(reader, false)?;
                dais_seq_data.append(&mut records);
            }
            Err(e) => {
                eprintln!("Error processing file: {e}");
            }
        }
    }

    Ok(dais_seq_data)
}

/// Read in dais-ribosome ins file fto `DaisSeqData` struct
pub fn dais_ref_seq_data_collection(
    dais_path: impl AsRef<Path>,
    organism: &str,
) -> Result<Vec<DaisSeqData>, Box<dyn std::error::Error>> {
    // Construct the glob pattern for matching files
    let pattern = format!(
        "{}/data/references/*{}.seq",
        dais_path.as_ref().display(),
        organism
    );

    let mut dais_seq_data: Vec<DaisSeqData> = Vec::new();

    // Use the glob crate to find all matching files
    for entry in glob(&pattern)? {
        match entry {
            Ok(path) => {
                let file = File::open(&path)?;
                let reader = BufReader::new(file);
                let mut records: Vec<DaisSeqData> = process_txt(reader, false)?;
                dais_seq_data.append(&mut records);
            }
            Err(e) => {
                eprintln!("Error processing file: {e}");
            }
        }
    }

    Ok(dais_seq_data)
}

/// Read in dais-ribosome ins file fto `DaisSeqData` struct
pub fn di_stat_data_collection(
    di_stat_path: impl AsRef<Path>,
) -> Result<Vec<DIStatData>, Box<dyn std::error::Error>> {
    // Construct the glob pattern for matching files
    let pattern = format!("{}di_stats.txt", di_stat_path.as_ref().display());

    let mut di_stats_data: Vec<DIStatData> = Vec::new();

    // Use the glob crate to find all matching files
    for entry in glob(&pattern)? {
        println!("{entry:#?}");
        match entry {
            Ok(path) => {
                let file = File::open(&path)?;
                let reader = BufReader::new(file);
                let mut records: Vec<DIStatData> = process_txt(reader, true)?;
                di_stats_data.append(&mut records);
            }
            Err(e) => {
                eprintln!("Error processing file: {e}");
            }
        }
    }

    Ok(di_stats_data)
}

/////////////// Data reading functions for Nextclade ///////////////

/// Collect read data created by IRMA and save to vector of `NextcladeData`
pub fn nextclade_data_collection(
    work_path: impl AsRef<Path>,
    virus: &str,
) -> Result<Vec<NextcladeData>, Box<dyn std::error::Error>> {
    let base = work_path.as_ref().display();

    let patterns: Vec<String> = match virus {
        "flu" => vec![format!("{}/flu*ha.tsv", base)],
        "rsv" => vec![format!("{}/rsv_a.tsv", base), format!("{}/rsv_b.tsv", base)],
        "sc2-wgs" => vec![format!("{}/sars-cov-2.tsv", base)],
        _ => return Err(format!("Unsupported virus type: {virus}").into()),
    };

    let mut nextclade_data = Vec::new();

    for pattern in patterns {
        for entry in glob(&pattern)? {
            match entry {
                Ok(path) => {
                    // Extract the base name of the file without extension
                    let dataset_name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .ok_or("Failed to get dataset name from file")?
                        .to_string();

                    let file = File::open(&path)?;
                    let reader = BufReader::new(file);

                    let mut records: Vec<NextcladeData> = process_txt_without_sample(reader, true);

                    // Add sample_id and dataset
                    for record in &mut records {
                        record.sample_id = record
                            .seq_name
                            .split(" | ")
                            .next()
                            .map(std::string::ToString::to_string);

                        // Add the dataset name derived from the TSV file
                        record.dataset = Some(dataset_name.clone());
                    }

                    nextclade_data.append(&mut records);
                }
                Err(e) => eprintln!("Error reading file: {e}"),
            }
        }
    }

    Ok(nextclade_data)
}

#[cfg(test)]
mod tests {
    use super::*;

    // bogus struct for testing deserialization of irma frequencies
    #[derive(Debug, Deserialize)]
    struct FrequencyRecord {
        #[serde(
            rename = "Frequency",
            deserialize_with = "deserialize_optional_frequency"
        )]
        frequency: Option<f64>,
        #[serde(rename = "Label")]
        _label: String,
    }

    // tests tsv reading of frequency data with `NA`/empty values
    #[test]
    fn deserializes_irma_na_and_blank_frequencies_as_null() {
        let input = b"Frequency\tLabel\nNA\tna_frequency\n\tempty_frequency\n0.125\tcorrect_f64\n";
        let mut reader = ReaderBuilder::new()
            .delimiter(b'\t')
            .has_headers(true)
            .from_reader(&input[..]);

        let records: Vec<FrequencyRecord> = reader
            .deserialize()
            .collect::<Result<_, _>>()
            .expect("frequency rows should deserialize");

        assert_eq!(records.len(), 3);
        assert_eq!(records[0].frequency, None);
        assert_eq!(records[1].frequency, None);
        assert_eq!(records[2].frequency, Some(0.125));
    }

    #[test]
    fn deserializes_all_alleles_with_na_values() {
        let input = b"Reference_Name\tPosition\tAllele\tCount\tTotal\tFrequency\tAverage_Quality\tConfidenceNotMacErr\tPairedUB\tQualityUB\tAllele_Type\nB_PA\t774\tN\t2\t0\tNA\t0\tNA\tNA\tNA\tConsensus\n";
        let records: Vec<AllAllelesData> = process_txt_with_sample(&input[..], true, "s1")
            .expect("NA values should deserialize");
        assert_eq!(records[0].paired_ub, None);
        assert_eq!(records[0].quality_ub, None);
        assert_eq!(records[0].allele_frequency, None);
    }

    #[test]
    fn deserializes_optional_hmm_position_na() {
        let input = b"Reference_Name\tPosition\tCoverage Depth\tConsensus\tDeletions\tAmbiguous\tConsensus_Count\tConsensus_Average_Quality\tHMM_Position\nB_PA\t1\t1\tA\t0\t0\t1\t37\tNA\n";
        let records: Vec<CoverageData> = process_txt_with_sample(&input[..], true, "s1")
            .expect("NA HMM position should deserialize");
        assert_eq!(records[0].hmm_position, None);
    }
}
