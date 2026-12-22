"""Run with Python 3 to rebuild labels.txt in models.tsv order.

@N references the existing Model Changer catalog. The optional --review
writes a local comparison in the working directory.
"""
from collections import Counter
from pathlib import Path
import re
import sys

HERE = Path(__file__).parent
rows = [line.split("\t") for line in (HERE / "models.tsv").read_text().splitlines()]
source = (HERE / "../player/model_catalog.rs").read_text(encoding="utf8")
catalog = dict(re.findall(r'ModelDef { id: "([^"]+)", label: "([^"]+)"', source))
indices = {name: i for i, name in enumerate(catalog)}

# Camel case marks real word boundaries, including proper names.
compounds = """
AirlineAttendant AlderneyJoes AmmuNationCity AmmuNationPhils AmmuNationRural ArtMuseumStaff
BarHipsterStaff BarStaffEvents BarStaffTheVault BurgerShotStaff CarRentalStaff ChaceysStaff
ConcessionStaff DeliStaffEthnic DeliStaffHealthy DockWorker EquestrianStaff FactoryWorker
FarmWorkerMigrant FastFoodMarbles FleecaBankTeller FranksWaffles FuneralHomeStaff GasStation
HanksWafflesStaff HomeSlice MansionStaffHousekeeper MarinaAttendantFormal MarinaStaff
MigrantWorker MilkKing OceanariumStaffGeneral OceanariumStaffWetsuit ParkingAttendant
PawnShopStaff PeeweesStaff PolloDiabloStaff SanitationWorker ScooterBros ShopElectronics
ShopkeeperArtisanal ShopkeeperBodega ShopkeeperCarSales ShopkeeperEris ShopkeeperFleaMarket
ShopkeeperShoeStaff ShopkeeperShoeStaffMall ShopkeeperThriftHip ShopLiquor SpaStaff
SpeedwayStaff TacoBomb TollBoothAttendant WarehouseWorker WineryStaff WineryStaffCasual
YachtCaptain YachtCrew TattooPatron CrosstownCutz DaltonIslandHousekeeper KurtsBarber
SarasUnisexSalon BarnacleBeauties GabrielWexler PearlHouseSalon SalonBelle ClipFade
AttractionsStaff BikiniCarWash DancerNine1Nine WaitingStaffFormal FlightSchool AirboatDriver
AirfieldOperator AirplanePilot ArmoredTruckDriver BridgeOperator CarWashStaff CattleRancher
CellericaTenders CemeteryCaretaker ConstructionSupervisor DeliveryDriverCorporate
DeliveryDriverIndependent DriverCoachBus DriverFerry DriverPrivate DriverTrain FactoryWorkerSkilled
FarmWorkerDairy FarmWorkerRural GolferCaddy HelipadOperator JunkyardStaffRural LabResearcher
LoggingWorker MunicipalWorker MunicipalWorkerService NavyCasual NavyCombat NavyPilot
OperatorFerry ScrapyardStaff ShootingLodgeStaff ShootingRangeWorker SpeedwayStaffHighVis
TowTruckDriver UtilitiesWorker WildernessRanger MusicianRock NavyDressUniform SalonParez SalonPerez
PoliceDispatch PoliceBike PoliceHelicopter DirtyCops PrivateSecurity SecurityGuardPrison
SecurityGuardWarehouse FirefighterStation CoastGuard EliteCoastGuard EliteCoastGuardHeavy
EliteCoastGuardLight SecurityGuardGolfMarshal SecurityGuardZoo SprunkSecurity PrivateSecurityBodyguard
LocalBeach LocalGeneral RetireeParty RetireeBeachLocal RetireeBeachwearParty DaywearCountryClubCasual
DaywearCountryClubElegant MotocrossRace MotorcycleSport MountainBiker MudParkParty SportsFan
WatersportsLocals CountryClubStaff CountryClubStaffBar CountryClubStaffRestaurant
ClubGay ClubGayCasual NightclubPromoter StripClubDelights
CashCity FinalChapter PolillaNegra San4San BestMan DealerGoon TourGuard HammerLady HotelWoman
SpearGunGuy WatchDealer RafaNavarro ValentinaBodyguard TheImmigrator FelixTheTen
TouristInternational TouristDaywear TouristGlam TouristBeachRefined TouristBeachwear TouristGeneral
TouristRevealingDaywear TouristShootingLodge TouristVacationShopping WatersportsTouristGlam
TouristHipster TouristGlamTwerk TouristStreetGlamRefined TouristRevealing TouristEuro TouristGlamRefined
TrailerPark MudPark LocalNightlife RetireeCasual RuralRetiree CriminalCity CriminalRural DaywearElegant
EnvironmentalProtestors CountryRural FishingRural HospitalPatients LocalDaywear MotorcycleClassic
NewAger NudistHippie NudistMudPark PilotHobby RecreationalHunters RuralHippie RydeMeDriver
RydeMePremiumDriver ScubaBoat ScubaDiving SpeedwayCrowd SwampFolk TownersStreet TrailerParkCity
WealthyMansion WealthyOldMoney StreetArtist PlasticSurgery CellericaExecutive CellericaMansion
CellericaRecruit LocalRefined PromoterGirl AltFashion
BartenderDive BaristaFranchise BaristaHipStaff RestaurantStaffFancy RestaurantStaffHostCasual
RestaurantStaffHostFormal RestaurantStaffIceCream RestaurantStaffRuralDinner BartenderNine1Nine
HotelStaffBell HotelStaffBellHip HotelStaffValet HotelStaffValetSupervisor
UtilityPole ElectricBox WallLight CeilingLight TrafficLight WatchFace PathLight RollingPapers
ReadyMeal CigarBox CoolBox FenceWood FenceWire FenceRail CaribbeanSun BlancGiroux HollowEarth
BoardGame PaperRoll StonePanel LicencePlate FloorLight CreditCard RushwoodLogging TrafficBarricade
JuiceLoose CincoDeBlotto ToiletRoll ShootingRange PhotoFrame DryFruits RightWing CherryPopper
AlliedCrystal WatsonBay CableSpool PrideBrew MissingTourist BarrenLand AztecaGold ClearanceBar
ProteinBar UniqueLooks NoParking GatorPlaza WavingFlag FireHydrant TrafficDrum UtilityPipe BikeTrail
WaffleHouse PoliceStation LaundryBasket BeanMachine MetalPatio PoolTable FestoonLight BreezeBlock
RealEstate PressureWasher CarBodyParts SocialMedia StripClub OceanBeach NudeBeach ImpactBarrier
StalledBoat SecretHatch WoodLattice MetalTrellis SolarPanel BeachBall FruitCollection FishingNet
JaguaClub SaltySquid SprayPaint ImpactBox FoodTruck BurgerWrapper VoodooTiki ExitLight FlightCase
LightTower LightningRod RopeLightPole SamAndBlunt YardSaleShirt MysteryPhotos StoneStack EnergyCans
HardDrive SmokePrince SafetySwitch ClassicHubcap GrassRivers PaddlingPool PeachSign RestrictedArea
AntiSugar FireRescue NoSwimming CrimeWatch SlowSpeed RoofTiles PaintRoller FerrisWheel KeelBlock
MetalBars MetalBunker MedCenter TigerCage UncleJackLiquor ViceCityHospital FleaMarket StormDrain
CinnamonSurprise PowderBottle BlackDragon JunkEnergy MopBucket SprayBottle TileAdhesive WashBottle
WaterCooler JohnSamuels ChateauVezelay RockfordHill CafeCaballo SugarFish PinaColada RumRunner
FrozenFood LittleAngel SafeHouse ParadiseWine DisplayRack BenchPress BedPillow AutoProducts
RaceLight WeldingTorch AnalogueMixer BankOfLiberty BrakeFluid ExhaustMuffler GreaseNation
ChargingPoint ClothPile TanningOil DogCookie StoneMarker OxygenCylinder ConstructionPile SpeedLimit
ViewingScope SwimmingPool AtlantisHotel CordeliaHotel ImperialHotel SeahorseHotel ShermanHotel
TheDominionHotel TheShores TennisBall CircuitBoard OrangeSign RideGlide BooneSpeedway StickyRib
ViceSeven ForPedestrian CartelKidnap LowFlying CruiseGate EvergreenMallDirection HomeForSale
ParkingZone NoCamping NoLoitering PublicPark DividedHighway KeepRight LeftCurve LandAvailable
SiliconePipe CrackPipe StackedPots GroundPipe CableRoll FerryDock PaddockAccess SpeedTruck WyattMotors
NorthGate ControlPanel GarageSwitch ClosetDoor LifeguardHut RollerSwitch FloorCleaner HydraulicHanger
NuclearPowerStation CeilingPanel HatchDoor DoorBashed HookSafety BathPanel WallFiller
ReceiptBox SecurityBox WaterButt DeadMouse KarmaKiller MooseLove ZombieJuice TalcumPowder BottleOpener
TraumaKit JewelryBag PaintStripper SodiumBromide SulfuricAcid GarmentBag TackleBox SodaBottle
AssaultRifle WelcomeBox NetworkBox PersonalBox RocketFuel ErisBasketballCourt WateringCan
CrimsonHarlot FlamantRose GalileoPark SpreadEagle SweetTush TwistedDesire TwoRoosters ValleyBike
DoubleCross NaturesLoaf LongSlice PizzaThis DragonFruit BananaSplit BloodyMary BlueLagoon IcedLatte
ClucklessWonder DaddyRooster JuniorRooster AvianPlate CeremonialCup HashBrown HamCheese FoodTrolley
CupboardDoor FishingHotspots PoppysCakes WoodenPlate ZoomBurger FruitShots ArlosKitchen NoFishing
ParadiseWines CandyFish BlackHoles LicensePlate GlassFrame ColdStorage DrugTripChair GunLocker
LockerKey AlbanyHotel SevenSeas TableGlobe WireFrame BridgeLight GroundLight PointLight
RotatingBeacon LightSwitch HalfCylinder PatriotBeer TimingLight AnimalFeed BlueCourt BrakeDisc
CoilSpring BananaBunch EdgeBrush BubbleWrap ShoulderRig ClipperCleaner CoconutMilk CardIndex
ChainedPadlock CigarCutter BearerBonds CottonBuds BatteringRam CeleryStalk CeramicUrn FileFolder
GamingBackpack LinedPaper PhoneTripod PrisonAnklet SageStick ToiletPaper MixingBowl CandyCane
FakeGrave BurialGlove FuneralMask LlamaFigurine MaleFigurine SacrificialKnife SaintFigurine
BunkerHatch SilverBeltBuckle HorseFeeder FiberEnclosure FitnessClass HairDryer HairPomade
HairRibbons HairTongs ForearmBone ThighBone InspectionChamber CarabinerChain GraysonMotel
ChildDrawing HairClipper GambrelHook MilkSplatter MissingPerson EggHolder ReceptionMap BankHeist
StickyNote QuestionMarks HanksWaffles LitterTray LobsterTrap LogCluster ChartHolder TongueDepressor
BlueLobster HighTideHotel YellowJack MetalDetector MotionSensor NailPolish PaperPack PeanutButter
TouristTown EvidenceMarkers PushButtonSwitch SteelStack SteroidVial GauzeWipes SmokeFluid
HairRoller WasherWand WeedWacker ArcadeGame CheeseBalls ClubParty SportsCarRental MirrorBall
OceanViewHotel RamenSushiBar GuitarPedal DivingBoard WarningFlags ViceBeach TowAwayZone SoccerBall
EquipmentCart SwissBall GreenScreen PoliceShield SpeedRamp AdvertSign AppleSign ArrowSign BlackEagle
RecruitmentSign BodyPaint SeaSharks CostaRica ElSalvador SaintKitts TransferBoard AirFilters
BlueHorizon HardwareStore OrganicFarm TheRedLotus WildPaths NoTrespassing AmbrosiaRacewayPark
CarParking IslandRules NoPedestrians ResidentsParking CampKelly CoastGuard ContaminatedWater
DodoFreeway DonateBlood DoNotPoop DoNotDisturb DreamHouse EmergencyAccessOnly EnglishClasses
FarmAccess FarmFreshProduce RedHotRods FreshProduce GetawayCafe DistanceMarker HeightLimit
LeftTurnFork LeonidaKeys PortGellhorn TractorParts LocalAccess LoggingAhead VisitorCenter
WonderIsland MarinaHotel MarlinsBaitShop OutOfTowners MilitaryArea NoticeBoard ParkingSign
NoDumping PermitOnly OfficeSpace HotelGuest PortOffice QuarryZone RadialCrane RailCrossing
NoLeftTurn NoRightTurn NoStanding NoStopping StayInLane TurnRight RightTurnFork SafetyInstruction
SaleLease SignalAhead AnimalShows WarningSign StatePark TrolleyStop LeftHairpin LeftReverse
RightCurve RightHairpin SharpCurve PawnGunShop RadarBase HighSugar StrongCurrent CableMarker
StreetTrash AviationBall PayAtMeter PrivateRoad FloodMarker RoadHazard RoadSplit SmallPost
WindingRoad TrafficPaddle TrafficSign PoliceTape BoatChase CutoffSaw DictationMachine WireSecurity
MethanePipe DrillHousing FloorTiles GardenHose PlasticPipe CrimeScene CircularSaw DrillPress PowerReel
SandingBlock DieselDelivery RopeFloat OversizedTire BoatTours AuthorizedVehicleOnly EmergencyVehicleOnly
RentalBoat SeaplaneBase BoatTrailer NoTrucking SmallBoats
MurphysLuck DefenderLock FlushingChamber MopAutoParts WeaponWallSpawn FortuneAndSon LoudAndBrave
FortuneSons HomiesSharp RagazziBitter AlternatorsCrate ChateauGarg ChateauRosenburg CostaDelPerro
GodenteCristiano KitchenMessy SlushBigChug GlassStillage AndriaCoffee NovellaFruit PatersonFruit
TangelFruitPacking CheddaCatfish BondsBistro PattysOysters PfisterNeon HobbsMilford ScentsOfFree
BarnScraper MangumDairy BrownStreak ImpotentRage JeffsCamper ShapeCharge WhaleHammock HollowGlobe
DemitasseSpoon DesertSpoon DriveThrough EasternCargo BonelessRib RebelRooster CluckinShells BonnieClyde
NakedInvisibleMan LewisCooper PapaAudacity BenefactorDubsta BravadoBanshee BravadoGauntletH EnusJubilee
EnusParagon GalivanterBal GrottiCarbonizare GrottiItali GrottiItaliFuria InveteroCoq OceltoJugular
PegassiInclassic PegassiTempesta PegassiToros PegassiZorrusso PegassoVitello PfisterGrowler TruffadeThrax
UbernachtCypher RodgersRanch CherryPicker CousinCarlos PalookaGrande PompanoBistro FatherAbrahams
ArmTheNation BubblebumGum ParaBocadillos BittyBangers BillyBullseye UppersAndDowners PodiumSports
ThrillbillyClub AntoniosCiboVeloce CharlestonHotelBar DeliciosoGrill DiangeloBakery FranksGrillHouse
HarlequinHotel TheBuckingham ThreeDelegatesHotel CowboySprayer MilitaryMemoir CapriJackals SaintVicent
BaysideFashion CafeCarraway DowntownCafe GrainOfTruth IslandDreams MaesJellies PerkinsDeli SeaScoopCafe
WatkinsGarage BasuraRetreat BrightSpring ChiqueiroResidents LotusVisitors MonezzaHeights OrdureChiqueiro
BrokenSpines HamletRoute CellericaCult ChevalierHome DonovanRoeder GraceCommunity GraysonAssembly
GrayStorage BooBoutique HazelwoodNursery HypercarSale JackOfHearts ShrimpNSave LeonidaBillboard
QuincyGriffin RosaBetzPlaza SchlottConstruction ShellardFarm NealAndSimms FreightFate
ThorpeAdventures TranquilEyes NorwoodProperty AvenueContractors TempleParks VitusMedicalCenter
WatkinsPark WatsonBayDodo BrokenOakRanch WildHogAirfield LeonidaCoastalRailroad CorporateMachine
ChannelLock MudslideCar GleaminWheelz MarshlandBoat TrucksRightWay SunsetSeaplanes DownTimeCafe
KeysStash CasinoStaff TattooParlour SmokeAlarm CabinDoor
DriveThru GoPostal RaizDelMal FinFarm ClownMan EgoChaser HighHeel AssetPlace DuneLoader
StashLid DripVape GunRange WetFloor RopeTyre LiftCage FarmShop BearLake BoxTomb FlatRack BeerCan
MailSack NewsBox GrowBags BigBall SubPuzzle SodaCans CarParts AirWater CoatRack TankTop DishRack
DrugSub FlipFlop VegLabel GoldCoin KeyLock DeepEyes TikiMan TurfBale PlateTree AjaxGym RiceCity
XeroGas TowZone ExitRamp LaneEnd DropOff DriveIn CableTie FireHose MitreSaw HighRise BusOnly
OneWay WrongWay NoTrucks CarusoQuay DeepRoots AdamsOlson BallLobber ParkSign FoodTray DogBowl
DoorLock OldLady OilDrum BreadBin FoodBag LiftBag StoreBox YardSale PackBox CableBox
CrabCake GreenTea GoldLeaf JamCup GlassPot WineRack BedTray CarSeat IceCube DeskBell HalfFull
StopBar AirHorn HairDye SoapDish CarPark CarPorch CrackTray ConeCastle FakeCash OldShoe
GatorTail RedSnapper DrugTrip SunDisc SprayGun GelPot GelTube OliveOil HairHood HairWax
FootBone HandRest HardHat DyePack LifeVest GasTank CarShell StripClock RopeHook GunMat YogaMat
ChumPool MudClub CapriClub CoolBeans HotDogs HotelDixon LeafLinks LeafShade BallPen BeachRose
ConeBall BigJoes TopFun HamletSign BigShots DirtyOar GoldenKoi MojitoMaes OpenHome CityExit
KeepOff CornMaze DeadEnd ExitOnly ForLease FireExit ShopHouse PetWaste ShowHome WoodSign
ChocoChips HeatGun NailGun SprayOil ShipBell UsedCar SkullFuel FireWitch HexKey JumpRope
GunCase PetFood ModShop BigHouse HighBay BusStop HardCase FirePit WildWest FirstAid
LifeRing PostLift SelfCare NoEntry TopChest CageDoor CandyBox VapeBox ThirdLeg MazeBank
UncleSam MonaLisa NavyBlue OffRoad HotDog SunCream ToolChest NoPass
FairyLight WorkLight GunStore IceCream DeepRed WallArt HayBale AirCon HalfMoon HeatLamp FastFood
BikeRack PhoneBox RoadCone GasMeter TyreWall GasPump BoatLift BikeHire CreditCard PoolBall
FeedBag BinBag WineGlass ToolBox TrafficCone FencePost ParkingMeter SignPost BarStool
PicnicTable CoffeeTable BookShelf TrashCan DoorFrame NoAccess KeepOut ForSale ViceCity
"""
terms = {s.lower(): re.sub(r"(?<!^)([A-Z])", r" \1", s) for s in compounds.split()}
terms.update({s.lower(): s for s in """
TV CCTV ATM LED DJ DVD BBQ PC US UK USA UFO LSD CD USB SUV GPS LCD MRI VHS EMT BMX SWAT
VIP RV ID DIY AC XL XS RF 5G
""".split()})


def aliases(table):
    for line in table.strip().splitlines():
        key, value = line.split(" ", 1)
        terms[key] = value


aliases("""
chainlink Chain-Link
fencetech Fence
fencechainlink Chain-Link Fence
lrgchainlink Large Chain-Link
bleuterd Bleuter'd
slidingrear Rear Sliding
aframe A-Frame
sml Small
lrg Large
nrrw Narrow
fluoro Fluorescent
dmg Damaged
conc Concrete
semiflush Semi-Flush
recycle Recycling
deco Decorative
gazeebo Gazebo
causway Causeway
readymealcontainter Ready Meal Container
drinkable Drink
tablesaw Table Saw
deskflag Desk Flag
recipsaw Reciprocating Saw
xraybox X-Ray Box
ledpanels LED Panels
cupplastic Plastic Cup
coattrench Trench Coat
chitsheet Chit Sheet
tranqdart Tranquilizer Dart
prybar Pry Bar
spycam Spy Camera
navlight Navigation Light
highvis High Visibility
haybailer Hay Baler
aligator Alligator
sunami Tsunami
passsenger Passenger
nopeds No Pedestrians
dontblock Don't Block
nouturn No U-Turn
noenter Do Not Enter
usbcable USB Cable
commcenter Comm Center
jewllers Jewelers
kitchroll Kitchen Roll
highend High-End
usflag US Flag
weselllies We Sell Lies
06post Post
03pole Pole
01akitpropref Kit
5gantenna 5G Antenna
papercup Paper Cup
xsml Extra Small
xlrg Extra Large
dmgd Damaged
doorssensor Door Sensor
cleaningsup Cleaning Supplies
drainunblock Drain Unblocker
strawberidaiquiri Strawberry Daiquiri
joeyssfkitchen Joey's Kitchen
nofishingswim No Fishing or Swimming
bumperfront Front Bumper
bumperrear Rear Bumper
solderringiron Soldering Iron
earstrechers Ear Stretchers
fountainyouth Fountain of Youth
jackolantern Jack-o'-Lantern
laundaryline Laundry Line
nasalcanula Nasal Cannula
pedcrossing Pedestrian Crossing
rfidscanner RFID Scanner
cutterplasma Plasma Cutter
signgeneric Generic Sign
retreatrecpath Retreat Rec Path
hwyvicecity Vice City Highway
leonardcolandfill Leonard Co Landfill
parkaptsign Park Apartment Sign
thebbqhouse The BBQ House
vlcgroupforlease VLC Group for Lease
pillarsingle Single Pillar
carbatpallet Car Battery Pallet
lurepredator Predator Lure
shorthairamerican American Shorthair
champ Champagne
ltblue Light Blue
dypink Pink
slidingc Sliding
slidingd Sliding
medwaste Medical Waste
rvpark RV Park
dvdcases DVD Cases
freshner Freshener
avacado Avocado
incence Incense
coctel Cocktail
solderring Soldering
anim Animated
veh Vehicle
apt Apartment
disp Display
ecola eCola
nine1nine Nine1Nine
grd Guard
ldr Leader
m7mara M7 Mara
koltandassoc Kolt and Associates
hiphop Hip-Hop
policeambient Police Officer
armoredswat Armored SWAT
lightarmoredswat Light Armored SWAT
privatesecurityhighend Private Security
tacticallight Light Tactical
tacticalheavy Heavy Tactical
policelighttactical Light Tactical Police
coastguardtacticalheavy Heavy Tactical Coast Guard
coastguardtacticallight Light Tactical Coast Guard
policeairporttacticallight Airport Tactical Police
officeworkersecurityreception Office Reception Security
attractionstaffzookeeper Zookeeper
attractionstaffmaintenance Attraction Maintenance
shopkeeperclothingstorefashion Fashion Shopkeeper
shopkeeperconveniencestorefranchise Convenience Store Clerk
shopkeeperconveniencestoremarket Market Shopkeeper
genmech Mechanic
dirtycop Dirty Cop
dirtycops Dirty Cop
billysgang Billy's Gang
nohead Headless
nohands No Hands
noarms No Arms
recru Recruit
rescu Rescue
priso Prison
heli Helicopter
helis Helicopters
escrt Escort
kidnp Kidnap
ambul Ambulance
""")

aliases("""
crestednorthern Northern Crested
crestedyellow Yellow-Crested
doublecrested Double-Crested
pekinamerican American Pekin
rarecolored Rare Colored
peregrineamerican American Peregrine
goldamerican American Gold
purpleamerican American Purple
herringamerican American Herring
shoulderedred Red-Shouldered
tailedredeastern Eastern Red-Tailed
bluegreat Great Blue
scrubflorida Florida Scrub
breastedspot Spot-Breasted
barnamerican American Barn
hornedgreateastern Eastern Great Horned
amazonredcrowned Red-Crowned Amazon
macawblueyellow Blue-and-Yellow Macaw
macawscarlet Scarlet Macaw
cockadedred Red-Cockaded
ninebanded Nine-Banded
brownbig Big Brown
ufoabduction UFO Abduction
aghlegendary Agh Legendary
whitetailed White-Tailed
capuchinwhiteheaded White-Headed Capuchin
roundtailed Round-Tailed
riveramericannorth North American River
rareblacksouthern Rare Southern Black
yorkshireamerican American Yorkshire
cottontaileastern Eastern Cottontail
coastgulf Gulf Coast
grayeastern Eastern Gray
searock Rock Sea
moraygreen Green Moray
morayspotted Spotted Moray
goliathatlantic Atlantic Goliath
threadatlantic Atlantic Thread
ambergreater Greater Amber
manowar Man-of-War
spanishatlantic Atlantic Spanish
eaglesouthern Southern Eagle
eaglespotted Spotted Eagle
mantaoceanicgiant Giant Oceanic Manta
hammerheadgreat Great Hammerhead
rednorthern Northern Red
atlanticnorth North Atlantic
bluefinatlantic Atlantic Bluefin
twohead Two-Headed
kingflorida Florida King
pythoninfluencer Influencer Python
rattlediamondbackeastern Eastern Diamondback Rattle
boxflorida Florida Box
bullamerican American Bull
bullcssmmghh Cssmmghh Bull
leopardsouthern Southern Leopard
treegreenamerican American Green Tree
landblue Blue Land
landcuban Cuban Land
stoneflorida Florida Stone
spinycaribbean Caribbean Spiny
pickeral Pickerel
""")
missing = {
    "crb_eagle_bald_m_01": "Bald Eagle (Male)",
    "crb_eagle_bald_m_02": "Bald Eagle (Male)",
    "crm_whale_humpback_m_01": "Humpback Whale (Male)",
    "ie_gsshp_f_00": "Gsshp (Female)",
    "ie_gsshp_m_00": "Gsshp (Male)",
}


def ped(kind, group, name):
    raw = catalog.get(name) or missing[name]
    raw = re.sub(r" #\d+$", "", raw)
    title, _, sex = raw.partition(" (")
    if group == "Named cast":
        title = re.sub(r" ?\d+$", "", title).replace("Bjj Douchebag", "BJJ")
        title = title.replace(" IN Law", "-in-Law").replace(" OF ", " of ").replace(" DE ", " De ")
    elif kind == "People":
        if title.startswith(("F Mannequin", "M Mannequin")):
            sex = "Female)" if title[0] == "F" else "Male)"
            title = title[2:].replace("Upper", "Torso")
        title = title.replace("Night Life", "Nightlife").replace("Fire Fighter", "Firefighter")
        title = re.sub(r"Gen Pop |Genpop|Red Neck | Pop\b| Xxl| Sexy| Athletic", "", title)
        title = re.sub(r"(?i)(high|low|mid|sexy)\b", "", title)
        title = title.replace("Yhotelstaff", "Hotel ").replace("Localbeachpop", "Local Beach")
        title = title.replace("Heavy", "") if group != "Public safety" else title
        title = title.replace("Nudist Nude", "Nudist").replace("Gen Mechanic", "Mechanic")
        title = title.strip()
        title = re.sub(r"^Security Guard (.+)", r"\1 Security Guard", title)
        title = re.sub(r"^Gen\b", "Resident", title)
    else:
        title = title.removeprefix("Generic ")
        if len(title + sex) > 34:
            title = title.removeprefix("Dog - ")
        title = re.sub(r"^Rare([a-z]+)", lambda m: "Rare " + m[1].title(), title)
        title = title.replace("Rare Blacksouthern", "Rare Southern Black")
    words = [terms.get(w.lower(), w[0].upper() + w[1:]) for w in title.split()]
    title = " ".join(dict.fromkeys(words)) or "Resident"
    for before, after in corrections.items():
        if before in title:
            title = re.sub(r"\b" + re.escape(before) + r"\b", after, title)
    title = re.sub(r"^Driver (.+)", r"\1 Driver", title)
    if group == "Everyday life":
        title = title.replace("Cuban", "Resident").replace("Nudist Nude", "Nudist")
        title = {"Casual": "Casual Wear", "Basic": "Everyday Wear", "Rural": "Rural Resident"}.get(title, title)
    if kind == "People":
        title = person(group, title)
    if group in ("Encounters", "Supporting roles"):
        title = re.sub(r"Player0\d", "Player", title)
        title = re.sub(r"^(\w+) (BMX Rider|Tower Influencer|Chainsaw Man|Robbers|Player|Bosses|Dealer)$",
                       r"\2 - \1", title)
    if group in ("Encounters", "Supporting roles") and " " not in title and title != "Extra":
        title = ("Encounter Extra " if group == "Encounters" else "Extra - ") + title
    if len(title) + len(sex) > 34:
        title = title.replace(" Casual", "").replace("American Pit Bull", "Pit Bull")
        title = title.replace("Eastern Diamondback", "E. Diamondback")
    return title.strip() + (" (" + sex if sex else "")


corrections = {

    "Security Prison Guard": "Prison Guard", "Security Guard Golf Marshal": "Golf Marshal",
    "Security Guard Zoo": "Zoo Security Guard", "Deli Staff Ethnic": "Deli Staff",
    "Dancernine1ninecuban": "Nine1Nine Dancer", "Nine1 Nine": "Nine1Nine",
    "Djhiphop": "Hip-Hop DJ", "Djtechno": "Techno DJ", "Junky": "Extra",
    "Vagrant": "Wanderer", "Pilot Hobby": "Hobby Pilot", "Hospital Patients": "Hospital Patient",
    "Nudist Hippie Nude": "Nudist Hippie", "Nudist Swinger Nude": "Nudist Swinger",
    "Delivery Driver Food": "Food Delivery Driver", "Operator Ferry": "Ferry Operator",
    "Factory Worker Skilled": "Skilled Factory Worker", "Farm Worker Dairy": "Dairy Farm Worker",
    "Farm Worker Rural": "Rural Farm Worker", "Farm Worker Migrant": "Migrant Farm Worker",
    "Musician Rock": "Rock Musician", "Shopkeeper Sea Food Vendor": "Seafood Vendor",
    "Shopkeeper Car Sales": "Car Salesperson", "Shopkeeper Shoe Staff Mall": "Mall Shoe Store Staff",
    "Shopkeeper Shoe Staff": "Shoe Store Staff", "Shop Electronics": "Electronics Shop",
    "Shop Liquor": "Liquor Shop", "Shopkeeper Clothing": "Clothing Shopkeeper",
    "Shopkeeper Jewelry": "Jewelry Shopkeeper", "Bartender Dive": "Dive Bar Bartender",
    "Hotel Staff Bell": "Hotel Bell Staff", "Hotel Staff Front Desk": "Hotel Front Desk",
    "Barista Franchise": "Franchise Barista",
    "Restaurant Staff Rural Dinner": "Rural Dinner Staff",
    "Daywear Country Club": "Country Club", "Country Club Staff Restaurant": "Country Club Dining Staff",
    "Restaurant Staff Beach Club": "Beach Club Dining Staff",
    "Mannequin Torso Headless": "Headless Torso", "Watersports Tourist Glam Swim": "Glam Watersports Tourist",
    "Cellericaaddict": "Cellerica Addict", "Househusbands": "Househusband",
    "Internationalbros": "International Bros", "Griffithranch": "Griffith Ranch",
    "Baristacuban": "Cuban Barista", "Bartendergeneral": "Bartender", "Lplsecurity": "LPL Security",
    "Runthagauntlet": "Run Tha Gauntlet", "Racewayambrosia": "Ambrosia Raceway",
    "Beachwearweird": "Beachwear", "Weird": "Resident", "Hotel Valetsupervisor": "Hotel Valet Supervisor",
    "Nudist Nude": "Nudist", "Gen Pop": "Resident", "Chainsawman": "Chainsaw Man",
    "Chart Shark Tiger": "Tiger Shark (Chart)", "Chase Tarantula Red-Knee": "Red-Knee Tarantula (Chase)",
    "Gold Finch": "Goldfinch", "Bull Frog": "Bullfrog", "Amber Jack": "Amberjack",
    "Rattle Snake": "Rattlesnake", "King Snake": "Kingsnake", "Macaw Parrot": "Macaw",
    "Black American Bear": "American Black Bear", "White American": "American White",
    "Red American Fox": "American Red Fox", "Redknee": "Red-Knee", "Shabby Casual": "Worn Casual Wear",
    "Poorrural": "Rural Resident", "PoorRural": "Rural Resident", "Junkie": "Resident",
    "Tweaker": "Resident", "Urbanredneck": "Urban Resident", "Partyredneck": "Party Guest",
    "Unstablecity": "City Resident", "Unstablerural": "Rural Resident", "Unstablepop": "Resident",
    "Criminalcitycrime": "City Crime", "Criminalinnercity": "Inner City Criminal",
    "Criminalscammer": "Scammer", "Entrepreneurbohemianrefined": "Bohemian Entrepreneur",
    "Entrepreneurbohemian": "Bohemian Entrepreneur", "Nudistunstablerevealing": "Nudist",
    "Nudistswinger": "Nudist Swinger", "Vagrantshirtless": "Shirtless Wanderer",
    "Eccentricraver": "Eccentric Raver", "Hipsterarty": "Artistic Hipster", "Sugarbaby": "Sugar Baby",
    "Sugardaddy": "Sugar Daddy", "Motocrosscity": "City Motocross", "Gaydaywear": "Gay Daywear",
    "Vicecityphony": "Vice City Phony", "Homelesseccentric": "Homeless Resident",
    "Homelessbeachbum": "Beach Regular", "Localrevealing": "Local", "Localgeneral": "Local",
    "Ruralsundrenched": "Rural", "Hiphopbeachparty": "Hip-Hop Beach Party",
    "Countryclubstaffmaintenance": "Country Club Maintenance", "Touristglamrefined": "Glam Tourist",
    "Touristrevealingdayweargay": "Tourist Daywear",
    "Guard Prison": "Prison Guard", "Security Guard Prison": "Prison Guard",
    "Security Guard Warehouse": "Warehouse Guard", "Police Bike": "Bike Police",
    "Police Airport": "Airport Police", "Police Beach": "Beach Police",
    "Police Boat": "Boat Police", "Clubdj": "Club DJ", "Djbeach": "Beach DJ",
    "Restaurant Staff Host": "Restaurant Host", "Restaurant Staff Ice Cream": "Ice Cream Staff",
    "Hotel Frontdesk": "Hotel Front Desk", "Hotel Restauranthost": "Hotel Restaurant Host",
    "Hotel Securityexterior": "Hotel Exterior Security", "Hotel Securityinterior": "Hotel Interior Security",
}


# Only infer roles supported by the group and ID. Mission scene names
# and site codes identify variants, not occupations.
people = {
    "Speedway Crowd Casual": "Speedway Spectator", "Ltf": "Worker - Ltf",
    "Nudist Swinger Nude": "Nudist Swinger",
    "Country Rural Casual": "Rural Resident Casual", "Rural Casual": "Rural Resident Casual",
    "Dodos Rising": "Dodos Rising Extra", "Myways": "Myways Extra", "Flushers": "Flushers Extra",
    "Corporate Formal": "Office Worker Formal", "Leisure": "Leisurewear",
    "Activewear Tennis Sport": "Tennis Player",
    "Boat": "Boater", "Beach": "Beachgoer", "Beach Swim": "Beachgoer Swimwear",
    "Local Beach": "Local Beachgoer", "Local Swim": "Local Swimmer",
    "Local General Swim": "Local Swimmer", "Rural Swim": "Rural Swimmer",
    "Gay Swim": "Gay Swimmer", "Beachwear": "Beachgoer", "Truck Surf": "Truck Surfer",
    "Tourist Beach": "Beach Tourist", "Tourist Beach Refined": "Refined Beach Tourist",
    "Tourist General": "Tourist", "Tourist International Swim": "International Tourist",
    "Tourist International Beach": "International Beach Tourist",
    "Tourist Snowbird": "Snowbird Tourist", "Tourist Snowbird Nightlife": "Snowbird Tourist Nightlife",
    "Tourist Euro Nightlife": "European Tourist", "Tourist Hipster Swim": "Hipster Tourist Swim",
    "Tourist Shooting Lodge": "Shooting Lodge Tourist", "Tourist Shooting Lodge Casual": "Shooting Lodge Tourist",
    "Tourist Glam": "Glam Tourist", "Tourist Glam Casual": "Glam Tourist Casual",
    "Tourist Glam Refined": "Refined Glam Tourist", "Tourist Glam Twerk": "Glam Tourist Twerk",
    "Tourist Vacation Shopping": "Shopping Tourist", "Tourist Beachwear Casual": "Casual Beach Tourist",
    "Plastic Surgery": "Plastic Surgery Patient", "Plastic Surgery Beach": "Beachgoer - Plastic Surgery",
    "Plastic Surgery Swim": "Swimmer - Plastic Surgery", "Scuba Diving": "Scuba Diver",
    "Scuba Boat": "Scuba Boater", "Shopping": "Shopper", "Fishing Casual": "Angler Casual",
    "Fishing Rural Casual": "Rural Angler Casual", "Towners Casual": "Town Resident Casual",
    "Towners Street Casual": "Town Resident Streetwear", "Mud Park": "Mud Park Visitor",
    "Mud Park Casual": "Mud Park Visitor Casual", "Trailer Park": "Trailer Park Resident",
    "Trailer Park Casual": "Trailer Park Resident Casual", "Trailer Park City": "City Trailer Park Resident",
    "Criminal City": "City Criminal", "Criminal Rural": "Rural Criminal",
    "Criminal City Casual": "City Criminal Casual", "Criminal Rural Casual": "Rural Criminal Casual",
    "City Crime": "City Criminal", "City Crime Casual": "City Criminal Casual",
    "Griffith Ranch": "Griffith Ranch Local", "Cellerica Mansion Casual": "Cellerica Mansion Extra",
    "Wealthy Mansion Casual": "Mansion Resident Casual", "Wealthy Old Money": "Wealthy Resident",
    "Nightlife": "Nightlife Regular", "Nightlife Casual": "Nightlife Regular Casual",
    "Basketball Sport": "Basketball Player", "Basketball Casual": "Basketball Player Casual",
    "Yoga Sport": "Yoga Practitioner", "Fitness Sport": "Fitness Enthusiast",
    "Motocross": "Motocross Rider", "Motocross Race Sport": "Motocross Racer",
    "City Motocross Casual": "City Motocross Rider",
    "Motorcycle Sport Casual": "Sport Bike Rider", "Motorcycle Classic Casual": "Classic Bike Rider",
    "Mud Park Party": "Mud Park Party Guest", "Hip-Hop Beach Party": "Hip-Hop Beach Party Guest",
    "Stu Party": "Party Guest - Stu", "Retiree Beach Local Casual": "Local Retiree - Beach",
    "Country Club Casual": "Country Club Guest Casual", "Country Club Elegant": "Country Club Guest Elegant",
    "Ambrosia Raceway Sport": "Ambrosia Raceway Extra", "Strip Club Delights": "Delights Club Extra",
    "Club Gay Nightlife": "Gay Clubgoer", "Club Gay Casual Nightlife": "Gay Clubgoer Casual",
    "Clubh": "Club Extra - Clubh", "Gymarg": "Gym Extra - Gymarg",
    "Hotel": "Hotel Extra", "Hotel Bell": "Hotel Bell Staff", "Hotel Front Desk": "Hotel Desk Staff",
    "Hotel Front Desk Hip": "Hotel Desk Staff Hip", "Security Prison Guard": "Prison Guard",
    "Police Helicopter": "Police Helicopter Crew", "Coast Guard Boat": "Coast Guard Boat Crew",
    "Police Dispatch": "Police Dispatcher", "Firefighter Station": "Station Firefighter",
    "Light Tactical": "Tactical Officer - Light", "Heavy Tactical": "Tactical Officer - Heavy",
    "UP Mmcops": "Police Officer - UP MM", "Boat Police": "Boat Patrol Officer",
    "Gas Station Uniform": "Gas Station Staff Uniform", "Construction Uniform": "Construction Worker Uniform",
    "Tattoo Parlour Casual": "Tattoo Parlour Staff", "Attraction Maintenance": "Attraction Maintenance Staff",
    "Country Club Maintenance": "Club Maintenance Staff", "Junkyard Staff Rural": "Rural Junkyard Staff",
    "Navy Casual": "Navy Member Casual", "Navy Combat": "Navy Member Combat",
    "Navy Dress Uniform": "Navy Member Dress Uniform",
}

workplaces = {
    "Alderney Joes", "Ammu Nation City", "Ammu Nation Phils", "Ammu Nation Rural",
    "Clothing Shop", "Deli Cafe", "Fast Food Marbles", "Franks Waffles",
    "Home Slice", "Jewelry Store", "Milk King", "Scooter Bros",
    "Electronics Shop", "Liquor Shop", "Taco Bomb", "Crosstown Cutz",
    "Saras Unisex Salon", "Barnacle Beauties", "Pearl House Salon", "Salon Belle",
    "Clip Fade", "Oomph", "Bikini Car Wash", "Flight School",
    "Gas Station", "Salon Parez", "Salon Perez",
}


def person(group, title):
    if group == "Named cast":
        return title
    if group == "Missions":
        code, _, scene = title.partition(" ")
        return f"Extra - {scene} {code}"
    if group == "Gangs" and not title.endswith(("Guard", "Leader", "Security", "Cooks")):
        return title + " Member"
    if group == "Trades and services" and title in workplaces:
        return title + " Staff"
    if group == "Supporting roles" and " " in title and not re.search(
            r"Player|Bosses|Dealer|Tech Bro|Extra", title):
        return "Extra - " + title
    return people.get(title, title)


def dimension(token):
    def metres(part):
        whole, _, fraction = part.partition("m")
        return (whole or "0") + ("." + fraction if fraction else "")
    return "x".join(map(metres, token.split("x"))) + " m"


technical = set("prefab prop am ld cs nc ped mission animref".split())
heads = set("""clutter sign flag door gate fence wall rail window roof chair table shelf sofa bench cabinet
desk locker stool light lamp bin dumpster box crate bag barrel bottle cup glass plate bowl jar
barrier bollard antenna parasol book poster statue trophy cart trolley vase magazine bed rack
container bucket pallet clock mirror rug lamp candle stand poster helmet pillow cushion ladder
tray towel pot switch counter curtain umbrella buoy boat trailer speaker fan vent post pole
drawer radio cabinet shed cooler tent basket screen board pipe""".split())
drinks = set("beer champagne wine soda whiskey gin rum tequila juice vodka water coffee drink".split())
packaging = set("bottle can pack box crate carton keg glass cup cooler cork".split())
states = set("open closed broken damaged empty full small large narrow shut locked burnt dirty clean lit unlit on off animated".split())


def prop(name):
    tokens = [t for t in name.split("_") if t and t not in technical]
    while len(tokens) > 1 and tokens[0] in "rub excon eat read collect conv orn com rob pu bk04".split():
        tokens.pop(0)
    if tokens[:2] == ["con", "bag"]:
        tokens = [t for t in tokens[1:] if t != "player"]
    if tokens[:2] == ["flag", "nation"]:
        tokens.pop(1)
    if tokens[0] in ("sign", "card"):
        tokens = [t for t in tokens if t != "reg"]
    # Some families explicitly contain S/M/L runs instead of L/R pairs.
    if tokens[0] in ("aircon", "animal", "baits", "produce", "camping", "cage"):
        sizes = {"l": "large", "s": "small", "m": "medium"}
        tokens = [sizes.get(t, t) for t in tokens]
    if len(tokens) > 1 and tokens[0] == "produce" and tokens[1] in ("box", "bucket", "crate", "bag"):
        tokens = tokens[1:]
        if "pile" in tokens:
            tokens.remove("pile")
            tokens.insert(0, "pile")
    if tokens[:2] == ["food", "box"] and len(tokens) > 2 and tokens[2] in ("pizza", "burger", "donut", "shrooms"):
        tokens = [tokens[2], "box", *tokens[3:]]
    if len(tokens) > 1 and tokens[0] == "drinkable" and tokens[1] in drinks:
        tokens.pop(0)
    words, extra = [], []
    for t in tokens:
        if size := re.fullmatch(r"(\d+)(cm|oz|ml|kg|deg)", t):
            extra.append(" ".join(size.groups()))
        elif "m" in t and re.fullmatch(r"(?:\d+m?\d*|m\d+)(?:x(?:\d+m?\d*|m\d+))*", t):
            extra.append(dimension(t))
        elif re.fullmatch(r"\d+[a-z]?", t) and (t.startswith("0") or not {"speed", "route"} & set(tokens)):
            continue
        elif t in ("l", "r"):
            extra.append("Left" if t == "l" else "Right")
        elif len(t) == 1 and t != "x":
            continue
        else:
            word = terms.get(t, t.title())
            if word.lower() in states or (t == "medium" and "m" in name.split("_")):
                extra.append(word)
            else:
                words.append(word)
    if not words:
        return " ".join(extra) or tokens[0].title()
    words = list(dict.fromkeys(words))
    first = words[0].lower()
    if first == "tool" and len(words) > 1 and words[1] in (
        "Table", "Bench", "Cabinet", "Wall", "Drawer", "Pouch", "Trolley", "Pegboard", "Tape", "Pipe", "Magnet"
    ):
        if len(words) == 2 or words[1] == "Trolley":
            words = [*words[2:], "Tool", words[1]]
        else:
            words.pop(0)
    elif first == "tool" and len(words) > 1 and words[1] in ("Diagnostic", "Survey", "Cutoff"):
        words = [*words[1:], "Tool"]
    elif first == "drink" and len(words) > 1 and words[1] in ("Soft", "Snowbird", "Slushsquatch"):
        words = [*words[1:], "Drink"]
    elif first == "pile" and len(words) > 2 and words[1] == "Box":
        words = [*words[2:], "Box Pile"]
    elif first == "menu" and len(words) >= 3 and words[1] in ("Table", "Stand"):
        extra.insert(0, " ".join(words[2:]))
        words = ["Table Menu"] if words[1] == "Table" else ["Menu Stand"]
    elif first == "card":
        series = words.pop(1) if len(words) > 1 else ""
        words = [*words[1:], "Card"]
        if series:
            extra.insert(0, series)
    elif first in drinks and any(w.lower() in packaging for w in words[1:]):
        vessels = [w for w in words[1:] if w.lower() in packaging]
        brand = [w for w in words[1:] if w not in vessels]
        words = [words[0], *vessels]
        if brand:
            extra.insert(0, " ".join(brand))
    elif first in heads and len(words) > 1:
        words.append(words.pop(0))
    elif first in ("food", "tool", "drink", "produce", "grocery", "snack") and len(words) > 1:
        if words[1] not in ("Tin", "Tray", "Row", "Stack", "Pack", "Display", "Box", "Bag", "Cart", "Shelf", "Can"):
            words.pop(0)
    if words and words[0] == "Con" and len(words) > 1:
        words = words[1:]
        extra.insert(0, "Con")
    title = " ".join(words).replace("Frag Bk04 Apartment Glass", "Apartment Glass")
    for old, new in prop_fixes.items():
        title = title.replace(old, new)
    if title != "Warning Sign" and title.startswith("Warning ") and title.endswith(" Sign"):
        title = title[8:-5] + " Warning Sign"
    if title.startswith("Speed ") and title[6:7].isdigit():
        title = "Speed Limit " + title[6:]
    extra = list(dict.fromkeys(extra))
    if "_grocery_baked_" in name and title == "Baked":
        title = "Baked Goods"
    if "_eat_" in name and title in ("Meltinmagic", "Meteorite"):
        title = title + " Snack"
    if "_orn_" in name and " " not in title and title not in ("Figure", "Figurine", "Ornament"):
        title += " Ornament"
    if "_rub_" in name and title in ("Armchair", "Mattress", "Sofa", "Table", "Drawers",
                                    "Fridge", "Oven", "Shelves", "Sneakers", "Washer", "TV", "Bike", "Tyre"):
        title = "Discarded " + title
    return title + (" (" + ", ".join(extra) + ")" if extra else "")


prop_fixes = {
    "Art Stack Book": "Art Book Stack", "Stack Book": "Book Stack",
    "Lamp Light": "Lamp", "Chandelier Semi-Flush Light": "Semi-Flush Chandelier",
    "Fishing Box Tackle": "Fishing Tackle Box", "Briefcase Bag": "Briefcase",
    "Air Con Int": "Interior AC Unit", "Air Con": "AC Unit", "ATM Int": "Interior ATM",
    "Mailbox Res": "Residential Mailbox",
    "Chemicals Clutter": "Chemical Clutter", "Colanders Clutter": "Colander Clutter",
    "Feathers Clutter": "Feather Clutter", "Pots Clutter": "Pot Clutter", "Trays Clutter": "Tray Clutter",
    "Pinstripes Tool Trolley": "Pinstriped Tool Trolley", "Bags Hanging Clutter": "Hanging Bag Clutter", "Ropes Hanging Clutter": "Hanging Rope Clutter",
    "Boxes Clutter": "Box Clutter", "Gloves Clutter": "Glove Clutter", "DVD Cases Clutter": "DVD Case Clutter",
    "Door Door": "Door", "Flag Nation": "Flag", "Fix Flag": "Fixed Flag",
    "Parking Reserved Sign": "Reserved Parking Sign", "Parking Police Sign": "Police Parking Sign",
    "Fence Wood Residential Gate": "Residential Wooden Gate", "Fence Wire Gate": "Wire Gate",
    "Fence Rail Gate": "Rail Gate", "Fence Wood Gate Post": "Wooden Gate Post",
    "Chain-Link Fence Gate Post": "Chain-Link Gate Post", "Chain-Link Fence Gate Frame": "Chain-Link Gate Frame",
    "AC Unit Portable": "Portable AC Unit", "Dog Bag Poop": "Dog Waste Bag", "Dogbowl": "Dog Bowl", "Foodtray": "Food Tray",
    "Gar ": "Garage ", "Com ": "Commercial ", "Res ": "Residential ",
    "Ind ": "Industrial ", "Int ": "Interior ", "Sec ": "Security ",
    "Heat Lamp Light": "Heat Lamp", "Stool Bar Chair": "Bar Stool",
    "Crib Bed": "Crib", "Fence Wood Gate": "Wooden Gate", "Chain-Link Fence Gate": "Chain-Link Gate",
    "Wood Fence": "Wooden Fence", "Wood Crate": "Wooden Crate", "Wire Gate Fence": "Wire Gate",
    "Wood Post Fence": "Wooden Fence Post", "Wood Hiking Fence": "Hiking Trail Fence",
    "Hinge Gate": "Hinged Gate", "Frame Gate": "Gate Frame", "Post Gate": "Gate Post",
    "Frame Fence": "Fence Frame", "Post Fence": "Fence Post", "Vent Roof": "Roof Vent",
    "Sign Sign": "Sign", "Flag Flag": "Flag", "Light Light": "Light", "Stack Box": "Box Stack",
    "Comind Door": "Commercial Door",
    "Stool Chair": "Stool", "Arm Chair": "Armchair",
    "Wood Chair": "Wooden Chair", "Wood Table": "Wooden Table", "Bar Stool Chair": "Bar Stool",
    "Wire Security Fence": "Security Wire Fence",
    "Frame Door": "Door Frame",
    "Pole Light": "Light Pole", "Speed Limit Sign Sign": "Speed Limit Sign",
    "Chain-Link Fence Fence": "Chain-Link Fence",
    "Picnic Table Table": "Picnic Table",
}


def previous(kind, name):
    parts = name.removeprefix("prop_am_").removeprefix("cs_").split("_")
    if kind == "Animals":
        parts = parts[2 if name.startswith("a_c_") else 1:]
    elif parts[0] in ("a", "s", "g") and len(parts) > 4:
        parts = parts[4:] + parts[:4]
    return " ".join(parts)


def build():
    labels = [prop(n) if k == "Objects" else ped(k, g, n) for k, g, n in rows]
    counts = Counter()
    result = []
    review = ["group\tid\told label\tnew label"]
    for (kind, group, name), label in zip(rows, labels):
        counts[group, label] += 1
        num = counts[group, label]
        if num > 1:
            label += f" #{num}"
        if len(label) > 36 or not label or not label.isascii():
            raise ValueError((name, label))
        review.append("\t".join((group, name, previous(kind, name), label)))
        result.append(f"@{indices[name]}" if catalog.get(name) == label else label)
    (HERE / "labels.txt").write_bytes(("\n".join(result) + "\n").encode())
    if "--review" in sys.argv:
        Path("spawner-names-review.local.tsv").write_bytes(("\n".join(review) + "\n").encode())


if __name__ == "__main__":
    build()
